//! The command line Moonframe reads for itself: its usage, and what the
//! words after the app's own options ask for.

use {
    super::own_options::Own,
    crate::{
        launch::AppSource,
        packages,
        paths::{self, Folders},
        profiles,
    },
    moonframe_core::AppLayer,
    std::path::{Path, PathBuf},
};

const USAGE: &str = "\
moonframe: a window laid out by Luau modules

Usage: moonframe [OPTIONS] [DIR]
       moonframe workflow <COMMAND>       Simple workflows (Unix chat builds), see workflow help
       moonframe [--user DIR] [--profile NAME] mod <COMMAND>
                                         install and share mods; see `mod help`
       moonframe [--user DIR] app <COMMAND>
                                         install whole apps as profiles; see `app help`
       moonframe [--user DIR] [--profile NAME] config KEY true|false
                                         set a flag declared by this app
       moonframe [--user DIR] [--profile NAME] history [COMMAND]
                                         undo and redo changes to your folder;
                                         see `history help`
       moonframe [--user DIR] [--profile NAME] doctor [--fix | --rollback]
                                         find what in your folder breaks the app,
                                         and move it aside; see `doctor help`
       moonframe [--profile NAME] mockup check|render|page|open|close FILE
                                         draw ideas for a UI with the app's own
                                         components; see `mockup help`
       moonframe [--profile NAME] variants new|check|draw|page|open|watch|try|apply DIR
                                         versions of the whole app side by side, each
                                         drawn as the real app; see `variants help`
       moonframe init [DIR] [--name NAME] [--path CHECKOUT]
                                         start an app of your own on the Moonframe
                                         library, or add one to a crate; see `init help`
       moonframe [--profile NAME] pane new [--agent NAME] [--cwd DIR] [PROMPT...]
                                         open a terminal tab in the running window,
                                         with an agent in it; see `pane help`
       moonframe bundle [--dist DIR] [OUT]
                                         build this app's bundle (for apps on the
                                         library; the starter's is `just bundle`)

  DIR           the built-in app folder: main.luau, style.luau, mods/, providers/
                (default: Contents/Resources/app in the bundle, else app
                beside the executable, else ./app)

The user's folder goes over it: a mod or provider there replaces the
built-in one of the same name, a main.luau replaces the shell, and a
style.luau is merged over the built-in one. Packages installed with
`moonframe mod install` go between the two.

Options:
  --user DIR    the user's folder (default: $XDG_CONFIG_HOME/moonframe,
                or ~/.config/moonframe)
  --no-user     the built-in app alone
  --profile NAME
                run the profile NAME: another app, kept in profiles/NAME in
                the user's folder, often one installed with `moonframe app
                install`. Its packages and mods are its own; only your
                style.luau and theme follow you into it
  --check       load every module, report problems, and exit without a window
  --release     Developer Mode off for this run: no Components…, Inspect
                Element, or Reload Modules (Developer Mode in the app menu
                switches it, and is kept)
  --dev         Developer Mode on for this run
  --background  open the window without bringing the app forward (for
                screenshots and scripts while someone is working)
  --component NAME
                open the components window on NAME as well
  --preview-only
                with --component, show only NAME's preview, filling the
                components window (for screenshots of it)
  --catalogue   print the component catalogue (markdown) and exit; fails if a
                component is broken or says nothing of when to use it
  -h, --help    show this help";

pub(super) struct Args {
    pub(super) folders: Folders,
    /// The host's selected source checkout, never its embedded-file cache.
    pub(super) checkout: Option<PathBuf>,
    pub(super) check: bool,
    /// Open without activating the app or focusing its window.
    pub(super) background: bool,
    /// The components window shows the chosen preview alone.
    pub(super) preview_only: bool,
    /// `--release`, or `--dev` (`Some(false)`); else as the bundle says.
    pub(super) release: Option<bool>,
    pub(super) catalogue: bool,
    pub(super) component: Option<String>,
    /// The command this run is for instead of the window, with its words.
    pub(super) command: Option<Command>,
    /// Links to the app's scheme on the command line, as Windows passes
    /// one; never the value of an option (`--user notes:work`).
    pub(super) links: Vec<String>,
}

/// A command a run is for instead of the window, with the words after it:
/// declared here once, read by [`parse_args`], run by `main`.
pub(super) enum Command {
    // keep-sorted start
    /// `app`, for profiles.
    Apps(Vec<String>),
    /// `bundle`, to bundle an app on the library.
    Bundle(Vec<String>),
    /// `config`, to set an app preference.
    Config(Vec<String>),
    /// `doctor`, to find broken files in the folder.
    Doctor(Vec<String>),
    /// `history`, to undo changes to the folder.
    History(Vec<String>),
    /// `init`, to start an app on the library.
    Init(Vec<String>),
    /// `mockup`, to draw ideas from the components.
    Mockup(Vec<String>),
    /// `mod`, for the package manager.
    Packages(Vec<String>),
    /// `pane`, for the running window.
    Panes(Vec<String>),
    /// `replay`, to draw a recorded window again.
    #[cfg(all(feature = "replay", target_os = "macos"))]
    Replay(Vec<String>),
    /// `variants`, to compare versions of the whole app.
    Variants(Vec<String>),
    // keep-sorted end
}

impl Command {
    /// Whether it is one of the development tools, which a build without
    /// `studio` refuses.
    fn needs_studio(&self) -> bool {
        match self {
            Self::Packages(_)
            | Self::Apps(_)
            | Self::History(_)
            | Self::Doctor(_)
            | Self::Mockup(_)
            | Self::Variants(_)
            | Self::Init(_) => true,
            Self::Bundle(_) | Self::Config(_) | Self::Panes(_) => false,
            #[cfg(all(feature = "replay", target_os = "macos"))]
            Self::Replay(_) => false,
        }
    }
}

pub(super) fn usage() -> &'static str {
    if cfg!(feature = "sealed") {
        "Usage: moonframe [--check] [--no-user | --user DIR] [--background]\n\n\
         This sealed executable runs only its bundled app. Settings and state\n\
         persist, but user source overlays and development tools are unavailable.\n\
         Rebuild the app to add capabilities removed from this executable."
    } else {
        USAGE
    }
}

pub(super) fn parse_args(
    argv: Vec<String>,
    host: Option<&AppSource>,
    keep: &[String],
    project: Option<&Path>,
) -> Result<Option<Args>, String> {
    let mut builtin = None;
    let mut user = paths::user();
    let bundled = paths::bundled();
    let mut check = false;
    let mut catalogue = false;
    let mut background = false;
    let mut preview_only = false;
    let mut release = None;
    let mut component = None;
    let mut command = None;
    let mut child = crate::variants::Child::default();
    let mut profile = None;
    let mut links = Vec::new();
    let mut args = argv.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" => return Ok(None),
            // A link to the app's scheme, as Windows passes one: the window's.
            link if moonframe_packages::relaunch::is_link(link) => links.push(arg),
            flag if crate::variants::Child::owns(flag) => {
                child.take(flag, args.next())?;
            },
            flag if flag.starts_with('-') => {
                let own = flag
                    .strip_prefix("--")
                    .and_then(Own::named)
                    .ok_or_else(|| format!("unknown option: {flag}"))?;
                let value = match own.needs() {
                    Some(what) => args.next().ok_or_else(|| format!("{flag} needs {what}"))?,
                    None => String::new(),
                };
                match own {
                    Own::Background => background = true,
                    Own::Catalogue => catalogue = true,
                    Own::Check => check = true,
                    Own::Component => component = Some(value),
                    Own::Dev => release = Some(false),
                    Own::Help => return Ok(None),
                    Own::NoUser => user = None,
                    Own::PreviewOnly => preview_only = true,
                    Own::Profile => {
                        if !packages::valid_name(&value) {
                            return Err(format!(
                                "`{value}` is not a profile name: use a-z, 0-9, - and _"
                            ));
                        }
                        profile = Some(value);
                    },
                    Own::Release => release = Some(true),
                    Own::User => user = Some(PathBuf::from(value)),
                }
            },
            "mod" | "mods" if builtin.is_none() => {
                command = Some(Command::Packages(args.by_ref().collect()));
            },
            "config" if builtin.is_none() => {
                command = Some(Command::Config(args.by_ref().collect()));
            },
            "history" if builtin.is_none() => {
                command = Some(Command::History(args.by_ref().collect()));
            },
            "doctor" if builtin.is_none() => {
                command = Some(Command::Doctor(args.by_ref().collect()));
            },
            // Like `app`, a folder's name too: the command only before its words.
            "mockup" | "mockups" if builtin.is_none() => {
                let rest: Vec<String> = args.by_ref().collect();
                if rest
                    .first()
                    .is_some_and(|word| crate::mockup::COMMANDS.contains(&word.as_str()))
                {
                    command = Some(Command::Mockup(rest));
                } else {
                    builtin = Some(PathBuf::from(&arg));
                    args = rest.into_iter();
                }
            },
            // Like `app`, a folder's name too: the command only before its words.
            "variants" | "variant" if builtin.is_none() => {
                let rest: Vec<String> = args.by_ref().collect();
                if rest
                    .first()
                    .is_some_and(|word| crate::variants::COMMANDS.contains(&word.as_str()))
                {
                    command = Some(Command::Variants(rest));
                } else {
                    builtin = Some(PathBuf::from(&arg));
                    args = rest.into_iter();
                }
            },
            // After DIR, as an agent runs it with the check command's
            // folders: `moonframe --user U DIR variants open X`.
            "variants" | "variant" if !matches!(command, Some(Command::Variants(_))) => {
                let rest: Vec<String> = args.by_ref().collect();
                if !rest
                    .first()
                    .is_some_and(|word| crate::variants::COMMANDS.contains(&word.as_str()))
                {
                    return Err(format!("unexpected argument: {arg}"));
                }
                command = Some(Command::Variants(rest));
            },
            // A folder's name too, unless DIR is there already: the command only
            // before its words. After DIR as the app itself asks for a film.
            #[cfg(all(feature = "replay", target_os = "macos"))]
            "replay" => {
                let rest: Vec<String> = args.by_ref().collect();
                if rest
                    .first()
                    .is_some_and(|word| crate::replay::is_command(word))
                {
                    command = Some(Command::Replay(rest));
                } else if builtin.is_some() {
                    return Err(format!("unexpected argument: {arg}"));
                } else {
                    builtin = Some(PathBuf::from(&arg));
                    args = rest.into_iter();
                }
            },
            "init" if builtin.is_none() => command = Some(Command::Init(args.by_ref().collect())),
            "bundle" if builtin.is_none() => {
                command = Some(Command::Bundle(args.by_ref().collect()));
            },
            "pane" | "panes" if builtin.is_none() => {
                command = Some(Command::Panes(args.by_ref().collect()));
            },
            // `app` is also the app folder's usual name (`moonframe app`),
            // so it is the command only before one of its words.
            "app" | "apps" if builtin.is_none() => {
                let rest: Vec<String> = args.by_ref().collect();
                if rest
                    .first()
                    .is_some_and(|word| profiles::COMMANDS.contains(&word.as_str()))
                {
                    command = Some(Command::Apps(rest));
                } else {
                    builtin = Some(PathBuf::from(&arg));
                    args = rest.into_iter();
                }
            },
            path if builtin.is_none() => builtin = Some(PathBuf::from(path)),
            extra => return Err(format!("unexpected argument: {extra}")),
        }
    }
    if cfg!(feature = "sealed") {
        if matches!(command, Some(Command::Bundle(_))) {
            return Err("a sealed executable cannot build app bundles".to_owned());
        }
        let app = bundled
            .as_ref()
            .ok_or("a sealed executable must run inside its app bundle")?;
        if builtin.is_some() || profile.as_ref().is_some_and(|name| name != &app.name) {
            return Err("a sealed executable only runs its bundled app".to_owned());
        }
    }
    if !cfg!(feature = "studio")
        && (command.as_ref().is_some_and(Command::needs_studio)
            || catalogue
            || component.is_some()
            || preview_only
            || release == Some(false))
    {
        return Err(
            "this build does not include development tools or package installation".to_owned(),
        );
    }
    child.start();
    // An app on the library: DIR is its own folder, over the toolbox.
    let (builtin, host, checkout) = match host {
        Some(source) => {
            let selected = builtin.or_else(|| paths::resources().map(|dir| dir.join("app")));
            let checkout = crate::branch_bar::host_dir(source, selected.as_deref(), project);
            let app = selected.unwrap_or_else(|| crate::embed::host_app(source));
            (
                crate::embed::toolbox_folder(),
                Some(AppLayer {
                    path: app,
                    keep: keep.to_vec(),
                }),
                checkout,
            )
        },
        None => (builtin.unwrap_or_else(crate::embed::builtin), None, None),
    };
    Ok(Some(Args {
        checkout,
        folders: Folders {
            builtin,
            host,
            user,
            profile: profile.or_else(|| bundled.as_ref().map(|bundle| bundle.name.clone())),
            bundled,
        },
        check,
        catalogue,
        background,
        preview_only,
        release,
        component,
        command,
        links,
    }))
}
impl Args {
    /// Whether this run opens the window, rather than a command or a check:
    /// only a window run claims the single-instance lock or hands over to a
    /// running app. (A command a build leaves out is refused as it is read.)
    pub(super) fn opens_window(&self) -> bool {
        self.command.is_none() && !self.check && !self.catalogue
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::parse_args;

    fn opens(words: &[&str]) -> bool {
        let argv = words.iter().map(|word| (*word).to_owned()).collect();
        parse_args(argv, None, &[], None)
            .unwrap()
            .unwrap()
            .opens_window()
    }

    #[test]
    #[cfg_attr(
        feature = "sealed",
        ignore = "a sealed build runs its bundled app alone, never a folder"
    )]
    fn only_a_window_run_opens_the_window() {
        assert!(opens(&[]));
        assert!(opens(&["--background"]));
        assert!(!opens(&["--check"]));
        assert!(!opens(&["pane", "list"]));
        assert!(!opens(&["config", "show_unread_count", "true"]));
    }

    #[cfg(all(feature = "replay", target_os = "macos"))]
    #[test]
    #[cfg_attr(
        feature = "sealed",
        ignore = "a sealed build runs its bundled app alone, never a folder"
    )]
    fn a_film_is_asked_for_with_the_app_s_folder_or_without() {
        let parsed = |words: &[&str]| {
            let argv = words.iter().map(|word| (*word).to_owned()).collect();
            parse_args(argv, None, &[], None)
        };
        let replays = |words: &[&str]| match parsed(words).unwrap().unwrap().command {
            Some(super::Command::Replay(words)) => words,
            _ => Vec::new(),
        };
        let film = ["film", "/day", "--out", "/film.mp4"];
        assert_eq!(replays(&[&["replay"], &film[..]].concat()), film);
        let within = ["--user", "/own", "apps/simple", "replay"];
        assert_eq!(replays(&[&within, &film[..]].concat()), film);
        // A folder of that name, and one word too many.
        assert!(replays(&["replay"]).is_empty());
        assert!(parsed(&["apps/simple", "replay"]).is_err());
    }
}
