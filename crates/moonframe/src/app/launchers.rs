//! `app:launcher`: the shell installs one of the app's mods as an app of its
//! own, changes it, takes it away, or lists those there are.

use {
    super::*,
    moonframe_core::LauncherRequest,
    moonframe_packages::launchers::{Installed, Launchers},
};

#[cfg(feature = "launchers")]
use {
    moonframe_core::{Launcher, LauncherAsk, LauncherIcon},
    moonframe_packages::launchers::{self as files, Shown},
    std::collections::BTreeMap,
};

/// The launcher `link` opens, if it is one's. Reads a file.
pub(super) fn linked(folders: &Folders, link: &Data) -> Option<Installed> {
    let of = crate::launchers::opens(link)?;
    Launchers::here(folders).ok()?.installed(of)
}

/// Has the launchers of an app that moved run it where it is now.
pub(super) fn refresh(folders: &Folders, cx: &App) {
    if !cfg!(feature = "launchers") || folders.user.is_none() {
        return;
    }
    let folders = folders.clone();
    cx.background_executor()
        .spawn(async move {
            let done = Launchers::here(&folders).map(|launchers| launchers.refresh());
            if let Ok(Err(problem)) = done {
                tracing::warn!("cannot update the installed apps: {problem}");
            }
        })
        .detach();
}

impl MoonframeApp {
    /// Does what the mod `from` asked with `app:launcher`, off the UI thread,
    /// and answers it.
    pub(super) fn launcher_request(
        &mut self,
        from: &str,
        request: LauncherRequest,
        cx: &mut Context<Self>,
    ) {
        if from.split('/').next() != Some(SHELL) {
            self.workspace.refuse(
                from,
                Error::new("`app:launcher`: only the shell installs apps"),
            );
            return;
        }
        if !self.built_with(from, cfg!(feature = "launchers"), "launchers") {
            return;
        }
        #[cfg(not(feature = "launchers"))]
        let _ = (request, cx);
        #[cfg(feature = "launchers")]
        self.change_launchers(from, request, cx);
    }

    #[cfg(feature = "launchers")]
    fn change_launchers(&self, from: &str, request: LauncherRequest, cx: &mut Context<Self>) {
        // What needs this thread first: the icon's drawing, or whether the
        // user picked the picture.
        let art = match &request.ask {
            LauncherAsk::Install(launcher) => Some(self.art(from, &launcher.icon, cx)),
            LauncherAsk::Remove(_) | LauncherAsk::List => None,
        };
        let (folders, renderer) = (self.folders.clone(), cx.svg_renderer());
        let from = from.to_owned();
        cx.spawn(async move |this, cx| {
            let answer = cx
                .background_spawn(async move {
                    let done = change(&folders, &request.ask, art, &renderer);
                    if let Err(problem) = &done {
                        tracing::warn!("app:launcher: {problem}");
                    }
                    request.answer(done)
                })
                .await;
            if let Some(answer) = answer {
                let _ = this.update(cx, |this, cx| this.deliver(&from, answer, cx));
            }
        })
        .detach();
    }

    #[cfg(feature = "launchers")]
    fn art(&self, from: &str, icon: &LauncherIcon, cx: &App) -> Result<Art, String> {
        match icon {
            LauncherIcon::Symbol { icon, color } => {
                let path = format!("icons/{}.svg", icon.name());
                let svg = cx.asset_source().load(&path).ok().flatten();
                let svg = svg.ok_or_else(|| format!("no icon named `{}`", icon.name()))?;
                let svg = String::from_utf8_lossy(&svg).into_owned();
                Ok(Art::Symbol { svg, color: *color })
            },
            LauncherIcon::Picture(path) => {
                let real = Path::new(path).canonicalize().ok();
                real.filter(|real| crate::render::images::is_granted(from, real))
                    .map(Art::Picture)
                    .ok_or_else(|| "`picture` is a file the user picked".to_owned())
            },
        }
    }
}

/// What an icon is drawn from.
#[cfg(feature = "launchers")]
enum Art {
    Symbol { svg: String, color: u32 },
    Picture(PathBuf),
}

#[cfg(feature = "launchers")]
fn change(
    folders: &Folders,
    ask: &LauncherAsk,
    art: Option<Result<Art, String>>,
    renderer: &SvgRenderer,
) -> Result<BTreeMap<String, Data>, String> {
    let launchers = Launchers::here(folders)?;
    match ask {
        LauncherAsk::Install(launcher) => {
            let png = match art.ok_or("no icon")?? {
                Art::Symbol { svg, color } => crate::launchers::icon::symbol(&svg, color, renderer),
                Art::Picture(path) => {
                    icon::read_icon(&path).and_then(|bytes| crate::launchers::icon::picture(&bytes))
                },
            }?;
            launchers.install(window(launcher), &launcher.name, shown(launcher), &png)?;
            Ok(BTreeMap::new())
        },
        LauncherAsk::Remove(of) => {
            launchers.remove(of)?;
            Ok(BTreeMap::new())
        },
        LauncherAsk::List => {
            let list: Vec<Data> = launchers.list().into_iter().map(listed).collect();
            Ok([("list".to_owned(), Data::from(list))].into())
        },
    }
}

#[cfg(feature = "launchers")]
fn window(launcher: &Launcher) -> files::Window {
    files::Window {
        of: launcher.of.clone(),
        id: launcher.id.clone(),
        props: moonframe_providers::to_json(&launcher.props),
        size: launcher.size,
    }
}

#[cfg(feature = "launchers")]
fn shown(launcher: &Launcher) -> Shown {
    match &launcher.icon {
        LauncherIcon::Symbol { icon, color } => Shown {
            icon: Some(icon.name().to_owned()),
            color: Some(format!("#{color:06x}")),
        },
        LauncherIcon::Picture(_) => Shown::default(),
    }
}

/// One as the shell hears it: `{ mod, name, icon?, color? }`.
#[cfg(feature = "launchers")]
fn listed(installed: Installed) -> Data {
    let fields = [
        ("mod", Some(installed.window.of)),
        ("name", Some(installed.name)),
        ("icon", installed.shown.icon),
        ("color", installed.shown.color),
    ];
    Data::map(
        fields
            .into_iter()
            .filter_map(|(key, value)| Some((key, Data::from(value?)))),
    )
}
