//! `app:launcher`: the shell installs one of the app's mods as an app of its
//! own, changes it, takes it away, or lists those there are.

use {
    super::*,
    futures::channel::oneshot,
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

/// The end of the last change asked for, in any window.
#[derive(Default)]
struct LastChange(Option<oneshot::Receiver<()>>);

impl Global for LastChange {}

/// Runs `change` once every one asked for before it is done, so the files end
/// as the last one asked, whichever window that was.
fn in_turn<F>(cx: &mut App, change: impl FnOnce(AsyncApp) -> F + 'static)
where
    F: Future<Output = ()> + 'static,
{
    let (done, ended) = oneshot::channel();
    let before = cx.default_global::<LastChange>().0.replace(ended);
    cx.spawn(async move |cx| {
        if let Some(before) = before {
            // Dropped, it ended as well.
            let _ = before.await;
        }
        change(cx.clone()).await;
        let _ = done.send(());
    })
    .detach();
}

/// Has the launchers of an app that moved run it where it is now.
pub(super) fn refresh(folders: &Folders, cx: &mut App) {
    if !cfg!(feature = "launchers") || folders.user.is_none() {
        return;
    }
    let folders = folders.clone();
    in_turn(cx, async move |cx| {
        cx.background_spawn(async move {
            let done = Launchers::here(&folders).map(|launchers| launchers.refresh());
            if let Ok(Err(problem)) = done {
                tracing::warn!("cannot update the installed apps: {problem}");
            }
        })
        .await;
    });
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
        let (folders, renderer) = (self.folders.clone(), cx.svg_renderer());
        let assets = cx.asset_source().clone();
        let (this, from) = (cx.weak_entity(), from.to_owned());
        in_turn(cx, async move |mut cx| {
            let picture = match &request.ask {
                LauncherAsk::Install(Launcher {
                    icon: LauncherIcon::Picture(path),
                    ..
                })
                | LauncherAsk::Draw(LauncherIcon::Picture(path)) => {
                    picked(&from, path.into(), &cx).await
                },
                _ => None,
            };
            let answer = cx
                .background_spawn(async move {
                    let done = change(&folders, &request.ask, picture, &*assets, &renderer);
                    if let Err(problem) = &done {
                        tracing::warn!("app:launcher: {problem}");
                    }
                    request.answer(done)
                })
                .await;
            if let Some(answer) = answer {
                let _ = this.update(&mut cx, |this, cx| this.deliver(&from, answer, cx));
            }
        });
    }
}

/// The file at `path`, if the user picked it for the mod `from`. Only this
/// thread knows what they picked, and the disk is asked off it.
#[cfg(feature = "launchers")]
async fn picked(from: &str, path: PathBuf, cx: &AsyncApp) -> Option<PathBuf> {
    let real = cx.background_spawn(async move { path.canonicalize().ok() });
    real.await
        .filter(|real| crate::render::images::is_granted(from, real))
}

#[cfg(feature = "launchers")]
fn change(
    folders: &Folders,
    ask: &LauncherAsk,
    picture: Option<PathBuf>,
    assets: &dyn AssetSource,
    renderer: &SvgRenderer,
) -> Result<BTreeMap<String, Data>, String> {
    let launchers = || Launchers::here(folders);
    match ask {
        LauncherAsk::Install(launcher) => {
            let png = drawn(&launcher.icon, picture, assets, renderer)?;
            launchers()?.install(window(launcher), &launcher.name, shown(launcher), &png)?;
            Ok(BTreeMap::new())
        },
        LauncherAsk::Remove(of) => {
            launchers()?.remove(of)?;
            Ok(BTreeMap::new())
        },
        LauncherAsk::List => {
            let list: Vec<Data> = launchers()?.list().into_iter().map(listed).collect();
            Ok([("list".to_owned(), Data::from(list))].into())
        },
        // A look alone, which needs no launchers here.
        LauncherAsk::Draw(icon) => {
            let png = drawn(icon, picture, assets, renderer)?;
            let path = files::keep_icon(&png)?.display().to_string();
            Ok([("path".to_owned(), path.into())].into())
        },
    }
}

/// `icon` as the PNG of an app's icon; `picture` is the file the user picked.
#[cfg(feature = "launchers")]
fn drawn(
    icon: &LauncherIcon,
    picture: Option<PathBuf>,
    assets: &dyn AssetSource,
    renderer: &SvgRenderer,
) -> Result<Vec<u8>, String> {
    match icon {
        LauncherIcon::Symbol { icon, color } => {
            let svg = assets.load(&format!("icons/{}.svg", icon.name()));
            let svg = svg.ok().flatten();
            let svg = svg.ok_or_else(|| format!("no icon named `{}`", icon.name()))?;
            let svg = String::from_utf8_lossy(&svg);
            crate::launchers::icon::symbol(&svg, *color, renderer)
        },
        LauncherIcon::Picture(_) => {
            let path = picture.ok_or("`picture` is a file the user picked")?;
            crate::launchers::icon::picture(&icon::read_icon(&path)?)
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

#[cfg(test)]
mod tests {
    use {
        super::in_turn,
        gpui_kit::TestAppContext,
        std::{cell::RefCell, rc::Rc, time::Duration},
    };

    #[gpui_kit::test]
    fn changes_are_made_in_the_order_they_were_asked_for(cx: &mut TestAppContext) {
        let made = Rc::new(RefCell::new(Vec::new()));
        for (name, takes) in [("install", 50), ("remove", 0), ("list", 10)] {
            let made = made.clone();
            cx.update(|cx| {
                in_turn(cx, async move |cx| {
                    let takes = Duration::from_millis(takes);
                    cx.background_executor().timer(takes).await;
                    made.borrow_mut().push(name);
                });
            });
        }
        cx.run_until_parked();
        assert!(made.borrow().is_empty(), "the first is not done");
        cx.executor().advance_clock(Duration::from_millis(50));
        cx.executor().advance_clock(Duration::from_millis(10));
        cx.run_until_parked();
        assert_eq!(*made.borrow(), ["install", "remove", "list"]);
    }
}
