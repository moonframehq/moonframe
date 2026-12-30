//! What a package holds and which files it can ship.

use {
    super::{App, DRAWN, git::git, printable, source::beside},
    moonframe_core::mod_name,
    moonframe_providers::{Kind, Manifest, PREBUILT},
    std::{
        fmt, fs,
        io::Read as _,
        path::{Path, PathBuf},
    },
};

/// What a package holds.
#[derive(Debug, Default, PartialEq)]
pub struct Contents {
    /// Only set while approving a download. A failed build discards it.
    pub(super) pending: Option<Box<crate::packages::consent::Pending>>,
    /// An app's `[app]`: it brings a shell, and runs in a profile.
    pub app: Option<App>,
    pub(super) mods: Vec<String>,
    providers: Vec<(String, Provider)>,
    /// Each wasm provider's capabilities the user is asked about, with
    /// what each lets it do.
    pub(super) asks: Vec<(String, Vec<(String, String)>)>,
    /// What it asks to do with the app's chats, with what each lets it do
    /// (see [`super::permissions`]).
    pub(super) permissions: Vec<(String, String)>,
    /// The jobs it does, one of which is enough for (see
    /// [`super::plugins::rivals`]).
    pub(super) provides: Vec<String>,
    /// Which answers already given stand for it (see [`Asking`]).
    pub(super) asking: Asking,
    /// Where it is, or will be once installed: what its providers'
    /// answers are kept under (see [`Contents::placed`]).
    pub(super) at: PathBuf,
    components: Vec<String>,
    style: bool,
    /// What an app ships beside it and requires (`./shared`), or turns on
    /// (`plugins_on`), by the path that names it: approved with the app, since a new version of the app
    /// brings a new version of them.
    beside: Vec<(String, Contents)>,
}

/// Which answers already given about its providers' capabilities stand
/// for a package, so it is not asked again.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Asking {
    // keep-sorted start
    /// A package newly installed or linked: none does, so a provider of the
    /// same name as one answered before never inherits its answer.
    Fresh,
    /// A linked package, checked again by `update`: an answer about the
    /// same reach stands, and its code is not asked about again (it is the
    /// user's own folder, used in place).
    Recheck,
    /// A package an app ships beside it, linked once the app was approved:
    /// only what that approval answered, in this same command, stands.
    Shipped,
    /// A new version of a package installed before: an answer about the
    /// same reach stands.
    #[default]
    Update,
    // keep-sorted end
}

/// How a provider in a package would run.
#[derive(Debug, PartialEq)]
pub(crate) enum Provider {
    /// A command, with the user's access.
    Process(Vec<String>),
    /// A socket it connects to: whatever listens there acts on what it
    /// sends, which may be any program of the user's.
    Socket(String),
    /// A Rust crate the app builds with Cargo, which runs its build code
    /// with the user's access; the component it builds runs sandboxed.
    Source,
    /// A prebuilt WebAssembly component run sandboxed without Cargo.
    Prebuilt {
        bundled: bool,
    },
    /// The app's own built-in provider of that name, run with the
    /// package's `[settings]`, which may widen what it does (git's
    /// `writers`).
    Native(serde_json::Value),
    /// A JSON file it publishes as it is; nothing runs.
    Static(String),
    Broken(String),
}

impl Contents {
    /// Reads the package in `folder`, which is installed as `name`, and an
    /// app's, what it ships beside it.
    pub(super) fn read(folder: &Path, name: &str) -> Result<Self, String> {
        let mut contents = Self::read_one(folder, name, false)?;
        let requires = contents
            .app
            .as_ref()
            .map(|app| {
                // What it turns on by itself runs as much as what it requires.
                let on = app.plugins_that_are_on();
                app.requires.iter().chain(on).cloned().collect::<Vec<_>>()
            })
            .unwrap_or_default();
        for source in requires {
            if let Some(path) = beside(Some(folder), &source)?
                && path.is_dir()
            {
                let name = path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or(&source)
                    .to_owned();
                let shipped = Self::read_one(&path, &name, false)?;
                contents.beside.push((source, shipped));
            }
        }
        Ok(contents)
    }

    /// Notes that it is, or will be once installed, at `at`, and what it
    /// ships beside it at their places inside it.
    pub(super) fn placed(&mut self, at: &Path) {
        self.at = at.to_owned();
        for (source, shipped) in &mut self.beside {
            shipped.at = at.join(source);
        }
    }

    /// Adds the linked packages at `links` inside `folder` that it does not
    /// already ship beside it: an update must not change what they run
    /// unasked just because it stopped requiring them.
    pub(super) fn add_links(&mut self, folder: &Path, links: &[PathBuf]) -> Result<(), String> {
        for inside in links {
            let source = format!("./{}", inside.display());
            let path = folder.join(inside);
            let listed = self
                .beside
                .iter()
                .any(|(shipped, _)| Path::new(shipped.trim_start_matches("./")) == inside);
            if listed || !path.is_dir() {
                continue;
            }
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or(&source)
                .to_owned();
            let linked = Self::read_one(&path, &name, false)?;
            self.beside.push((source, linked));
        }
        Ok(())
    }

    /// Reads a plugin shipped with the app, which may carry a prebuilt
    /// `provider.wasm` staged alongside the app bundle.
    pub(super) fn read_bundled(folder: &Path, name: &str) -> Result<Self, String> {
        Self::read_one(folder, name, true)
    }

    fn read_one(folder: &Path, name: &str, bundled: bool) -> Result<Self, String> {
        refuse_binaries(folder, bundled)?;
        let mut contents = Self {
            app: App::read(folder)?,
            permissions: super::permissions::declared(folder)?,
            provides: super::manifest::plugin(folder)?
                .unwrap_or_default()
                .provides,
            ..Self::default()
        };
        if contents.app.is_none() && folder.join("main.luau").is_file() {
            contents.mods.push(mod_name(name));
            return Ok(contents);
        }
        contents.mods = names(&folder.join("mods"), |path| {
            path.join("main.luau").is_file()
        });
        for provider in names(&folder.join("providers"), |path| {
            path.join("provider.toml").is_file()
        }) {
            let dir = folder.join("providers").join(&provider);
            // Read knowing every capability name it lists: the host's own
            // ones are not known here, yet each must be asked about.
            let listed = listed_capabilities(&dir);
            let listed: Vec<&str> = listed.iter().map(String::as_str).collect();
            let manifest = Manifest::load_declared(&provider, &dir, &listed);
            if let Ok(manifest) = &manifest {
                // Every wasm provider, even one that asks for nothing yet:
                // what it lists later, unanswered, is then off.
                if manifest.kind == Kind::Wasm {
                    contents
                        .asks
                        .push((provider.clone(), moonframe_providers::asked(manifest)));
                }
            }
            let how = match manifest {
                Ok(Manifest {
                    kind: Kind::Process { command },
                    ..
                }) => Provider::Process(command),
                Ok(Manifest {
                    kind: Kind::Socket { path },
                    ..
                }) => Provider::Socket(path),
                Ok(Manifest {
                    kind: Kind::Native,
                    settings,
                    ..
                }) => Provider::Native(settings),
                Ok(Manifest {
                    kind: Kind::Static { file },
                    ..
                }) => Provider::Static(file),
                Ok(Manifest {
                    kind: Kind::Wasm, ..
                }) if !dir.join("Cargo.toml").is_file() && dir.join(PREBUILT).is_file() => {
                    Provider::Prebuilt { bundled }
                },
                Ok(_) => Provider::Source,
                Err(problem) => Provider::Broken(problem.to_string()),
            };
            contents.providers.push((provider, how));
        }
        contents.components = names(&folder.join("components"), |path| {
            path.extension()
                .is_some_and(|extension| extension == "luau")
        })
        .into_iter()
        .map(|name| name.trim_end_matches(".luau").to_owned())
        .collect();
        contents.style = folder.join("style.luau").is_file();
        if contents.app.is_some() && !folder.join("main.luau").is_file() {
            return Err(format!(
                "{} is an app without a shell: it needs a main.luau",
                folder.display()
            ));
        }
        // One that only asks for something holds nothing.
        let holds = !(contents.mods.is_empty()
            && contents.providers.is_empty()
            && contents.components.is_empty());
        if !holds && !contents.style && contents.app.is_none() {
            return Err(format!(
                "{} is not a Moonframe package: it has no main.luau, mods/, providers/, \
                 components/, or style.luau",
                folder.display()
            ));
        }
        Ok(contents)
    }

    /// Its mods named in `writers`, the mods built-in providers trust with
    /// privileged messages (acp's agent starts, git's commit and push, docs'
    /// saves, usage's Keychain and SSH): a package's mod of that name takes the place of
    /// the user's, and with it that right. So does a component, listed as
    /// `components/<name>` (location's), and a mod whose name one like
    /// `window-*` covers. A component the app draws, listed as
    /// `drawn/<name>`, runs as the mod that draws it; an app may bring its own.
    pub(crate) fn writers<'a>(&'a self, writers: &'a [String]) -> impl Iterator<Item = &'a str> {
        self.mods
            .iter()
            .filter(|name| writers.iter().any(|trusted| covers(trusted, name)))
            .map(String::as_str)
            .chain(writers.iter().map(String::as_str).filter(|trusted| {
                let brings = |name: &str| self.components.iter().any(|own| own == name);
                match trusted.strip_prefix(DRAWN) {
                    Some(name) => {
                        let told = |one: &String| one.strip_prefix("components/") == Some(name);
                        self.app.is_none() && brings(name) && !writers.iter().any(told)
                    },
                    None => trusted.strip_prefix("components/").is_some_and(brings),
                }
            }))
    }

    pub(super) fn components(&self) -> impl Iterator<Item = &str> {
        self.components.iter().map(String::as_str)
    }

    pub(super) fn providers(&self) -> impl Iterator<Item = &str> {
        self.providers.iter().map(|(name, _)| name.as_str())
    }

    /// Check the files selected for publication without executing anything.
    pub(super) fn check_publication(&self, folder: &Path) -> Result<(), String> {
        if folder.join("main.luau").is_file() && folder.join("providers").is_dir() {
            return Err("Move main.luau to mods/<name>/main.luau to include providers.".into());
        }
        for (name, how) in &self.providers {
            if let Provider::Broken(problem) = how {
                return Err(format!(
                    "providers/{}: {}",
                    printable(name),
                    printable(problem)
                ));
            }
            if matches!(how, Provider::Prebuilt { .. }) {
                validate_prebuilt(folder, name)?;
            }
            #[cfg(feature = "wasm")]
            if matches!(how, Provider::Source) {
                let dir = folder.join("providers").join(name);
                moonframe_providers::check_wasm_source(&dir)
                    .map_err(|error| format!("providers/{}: {error}", printable(name)))?;
            }
        }
        Ok(())
    }

    /// Only for an approved download, before it becomes a live layer.
    /// A linked working folder keeps building on demand as it is edited.
    pub(super) fn build_providers(&self, folder: &Path) -> Result<(), String> {
        for (relative, part) in self.parts() {
            let root = folder.join(relative.unwrap_or_default());
            for (name, how) in &part.providers {
                match how {
                    Provider::Prebuilt { .. } => validate_prebuilt(&root, name)?,
                    Provider::Broken(problem)
                        if declares_wasm(&root.join("providers").join(name)) =>
                    {
                        return Err(format!(
                            "providers/{}: {}",
                            printable(name),
                            printable(problem)
                        ));
                    },
                    #[cfg(feature = "wasm")]
                    Provider::Source => {
                        let provider = Path::new("providers").join(name);
                        let dir = root.join(&provider);
                        let destination = part.at.join(&provider);
                        let cache = crate::paths::builds();
                        let artifact = moonframe_providers::build_wasm(&dir, &destination, &cache)
                            .map_err(|error| {
                                format!(
                                    "Cannot build {} for wasm32-wasip2: {error}",
                                    printable(name)
                                )
                            })?;
                        moonframe_providers::validate_wasm(artifact.as_ref()).map_err(|error| {
                            format!(
                                "Invalid Wasm provider {}: {}",
                                printable(name),
                                printable(&error)
                            )
                        })?;
                    },
                    _ => {},
                }
            }
        }
        Ok(())
    }

    /// The providers that would run code with the user's access.
    pub(crate) fn trusted(&self) -> impl Iterator<Item = (&str, &Provider)> {
        self.providers
            .iter()
            .filter(|(_, how)| {
                matches!(
                    how,
                    Provider::Process(_)
                        | Provider::Socket(_)
                        | Provider::Source
                        | Provider::Native(_)
                )
            })
            .map(|(name, how)| (name.as_str(), how))
    }

    /// A third-party binary needs consent even with no capabilities. Keep
    /// it separate from providers that run with the user's full access.
    pub(super) fn prebuilt_notices(&self) -> impl Iterator<Item = String> {
        self.parts().flat_map(|(from, part)| {
            part.providers.iter().filter_map(move |(name, how)| {
                if !matches!(how, Provider::Prebuilt { bundled: false }) {
                    return None;
                }
                let name = match from {
                    Some(from) => format!("{} (in {})", printable(name), printable(from)),
                    None => printable(name),
                };
                Some(format!(
                    "{name}: runs a precompiled WebAssembly binary in the sandbox. \
                     The app cannot verify it matches the source. Only allow it if you trust the publisher."
                ))
            })
        })
    }

    /// What needs a yes before it is installed, over every part, safe to
    /// show: the providers that run code as the user, each with how, and
    /// the mods and components named in `writers` that it replaces.
    pub(super) fn privileged(&self, writers: &[String]) -> (Vec<String>, Vec<String>) {
        let mut runs = Vec::new();
        let mut replaces = Vec::new();
        for (from, part) in self.parts() {
            let name = |name: &str| match from {
                Some(from) => format!("{} (in {})", printable(name), printable(from)),
                None => printable(name),
            };
            runs.extend(
                part.trusted()
                    .map(|(provider, how)| format!("{}: {how}", name(provider))),
            );
            replaces.extend(part.writers(writers).map(name));
        }
        (runs, replaces)
    }

    /// This package, then each one it ships beside it, with the requirement
    /// that names it.
    pub(crate) fn parts(&self) -> impl Iterator<Item = (Option<&str>, &Self)> {
        std::iter::once((None, self)).chain(
            self.beside
                .iter()
                .map(|(source, contents)| (Some(source.as_str()), contents)),
        )
    }
}

/// Only compile for validation when publishing or installing, never
/// while listing installed packages.
fn validate_prebuilt(root: &Path, name: &str) -> Result<(), String> {
    let path = root.join("providers").join(name).join(PREBUILT);
    #[cfg(feature = "wasm")]
    let result = moonframe_providers::validate_wasm(&path);
    #[cfg(not(feature = "wasm"))]
    let result: Result<(), String> = Err("this build lacks Wasm support".into());
    result.map_err(|error| {
        format!(
            "{}: {}",
            printable(&path.display().to_string()),
            printable(&error)
        )
    })
}

fn declares_wasm(dir: &Path) -> bool {
    fs::read_to_string(dir.join("provider.toml"))
        .ok()
        .and_then(|text| text.parse::<toml::Table>().ok())
        .is_some_and(|file| file.get("kind").and_then(toml::Value::as_str) == Some("wasm"))
}

/// The capability names a provider.toml in `dir` lists, as written.
fn listed_capabilities(dir: &Path) -> Vec<String> {
    fs::read_to_string(dir.join("provider.toml"))
        .ok()
        .and_then(|text| text.parse::<toml::Table>().ok())
        .and_then(|table| table.get("capabilities").cloned())
        .and_then(|capabilities| capabilities.as_array().cloned())
        .map(|names| {
            names
                .iter()
                .filter_map(|name| name.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

/// Files a package may hold that are not text: images, which a reviewer can
/// look at, known by how they start rather than by their name, so a
/// program cannot pass as `icon.png`.
const IMAGES: &[(&[&str], &[u8])] = &[
    (&["png"], b"\x89PNG\r\n\x1a\n"),
    (&["jpg", "jpeg"], b"\xff\xd8\xff"),
    (&["gif"], b"GIF8"),
    (&["webp"], b"RIFF"),
    (&["ico"], b"\0\0\x01\0"),
    (&["icns"], b"icns"),
];

/// Whether `bytes`, a file named with `extension`, are the image its name
/// says.
fn is_image(bytes: &[u8], extension: &str) -> bool {
    let Some((_, magic)) = IMAGES
        .iter()
        .find(|(extensions, _)| extensions.contains(&extension))
    else {
        return false;
    };
    bytes.starts_with(magic) && (extension != "webp" || bytes.get(8..12) == Some(b"WEBP"))
}

/// Allow text, recognized images and sandboxed provider components. A
/// link can point outside the reviewed package, so never follow one.
fn refuse_binaries(folder: &Path, bundled: bool) -> Result<(), String> {
    let mut opaque: Vec<String> = files(folder)
        .into_iter()
        .filter_map(|relative| {
            let path = folder.join(&relative);
            let shown = printable(&relative.display().to_string());
            if path.symlink_metadata().is_ok_and(|meta| meta.is_symlink()) {
                return Some(format!("{shown} (a link)"));
            }
            let extension = path
                .extension()
                .and_then(|extension| extension.to_str())
                .map(str::to_ascii_lowercase);
            if extension.as_deref() == Some("wasm") {
                if is_staged_provider_wasm(folder, &relative, bundled) {
                    return None;
                }
                return Some(shown);
            }
            let Ok(bytes) = fs::read(&path) else {
                return Some(shown);
            };
            let readable =
                is_text(&bytes) || extension.is_some_and(|extension| is_image(&bytes, &extension));
            (!readable).then_some(shown)
        })
        .collect();
    if opaque.is_empty() {
        return Ok(());
    }
    opaque.sort();
    Err(format!(
        "{} holds unsupported files: {}. Ship source, images or a Wasm component at \
         providers/<name>/provider.wasm beside a wasm provider.toml without a sibling Cargo.toml",
        folder.display(),
        opaque.join(", ")
    ))
}

/// The sole bytecode location accepted by both publication and installation.
pub(super) fn prebuilt_path(relative: &Path) -> bool {
    relative.file_name().is_some_and(|name| name == PREBUILT)
        && relative.parent().and_then(Path::parent) == Some(Path::new("providers"))
}

/// Check only the header when listing packages. Reserve the full interface
/// check for publication and installation.
fn is_staged_provider_wasm(folder: &Path, relative: &Path, bundled: bool) -> bool {
    if !prebuilt_path(relative) {
        return false;
    }
    let path = folder.join(relative);
    let Some(dir) = path.parent() else {
        return false;
    };
    let mut header = [0; 8];
    if fs::File::open(&path)
        .and_then(|mut file| file.read_exact(&mut header))
        .is_err()
    {
        return false;
    }
    if bundled {
        return header.starts_with(b"\0asm") && dir.join("provider.toml").is_file();
    }
    header == *b"\0asm\x0d\0\x01\0" && !dir.join("Cargo.toml").exists() && declares_wasm(dir)
}

/// Every file and link in `folder`, relative to it: in a git repository,
/// those it tracks and those it would (all of them, in a fresh clone), so a
/// linked folder's ignored build output does not count; elsewhere, every
/// one. A link is listed, not followed.
fn files(folder: &Path) -> Vec<PathBuf> {
    let listed = git(folder, &[
        "ls-files",
        "-z",
        "--cached",
        "--others",
        "--exclude-standard",
    ]);
    if let Ok(listed) = listed
        && folder.join(".git").exists()
    {
        return listed
            .split('\0')
            .filter(|path| !path.is_empty())
            .map(PathBuf::from)
            // Deleted but not yet committed.
            .filter(|path| {
                folder
                    .join(path)
                    .symlink_metadata()
                    .is_ok_and(|meta| meta.is_file() || meta.is_symlink())
            })
            .collect();
    }
    let mut found = Vec::new();
    let mut pending = vec![PathBuf::new()];
    while let Some(relative) = pending.pop() {
        let Ok(entries) = fs::read_dir(folder.join(&relative)) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = relative.join(entry.file_name());
            match entry.file_type() {
                Ok(kind) if kind.is_dir() && entry.file_name() != ".git" => pending.push(path),
                Ok(kind) if kind.is_file() || kind.is_symlink() => found.push(path),
                _ => {},
            }
        }
    }
    found
}

/// Whether a file's `bytes` read as text: valid UTF-8 without NUL bytes.
fn is_text(bytes: &[u8]) -> bool {
    !bytes.contains(&0) && std::str::from_utf8(bytes).is_ok()
}

/// The entries of `dir` that `keep` accepts, by name.
fn names(dir: &Path, keep: impl Fn(&Path) -> bool) -> Vec<String> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found: Vec<String> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| keep(path))
        .filter_map(|path| Some(path.file_name()?.to_str()?.to_owned()))
        .collect();
    found.sort();
    found
}

impl fmt::Display for Contents {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let list = |names: &[String]| {
            names
                .iter()
                .map(|name| printable(name))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let mut parts = Vec::new();
        if let Some(app) = &self.app {
            parts.push(format!("the app {}, with its shell", printable(&app.name)));
            if !app.keep.is_empty() {
                parts.push(format!("built-in mods it keeps: {}", list(&app.keep)));
            }
        }
        if !self.mods.is_empty() {
            parts.push(format!("mods: {}", list(&self.mods)));
        }
        if !self.providers.is_empty() {
            let providers: Vec<String> = self
                .providers
                .iter()
                .map(|(name, how)| format!("{} ({how})", printable(name)))
                .collect();
            parts.push(format!("providers: {}", providers.join(", ")));
        }
        if !self.components.is_empty() {
            parts.push(format!("components: {}", list(&self.components)));
        }
        if self.style {
            parts.push("a stylesheet".to_owned());
        }
        if let Some(app) = self.app.as_ref().filter(|app| !app.requires.is_empty()) {
            parts.push(format!("requires: {}", list(&app.requires)));
        }
        for (name, what) in &self.permissions {
            parts.push(format!("asks for {name}: {what}"));
        }
        for (source, contents) in &self.beside {
            parts.push(format!("ships {}, with {contents}", printable(source)));
        }
        f.write_str(&parts.join("; "))
    }
}

impl fmt::Display for Provider {
    /// Each argument of a command quoted on its own, so where one ends shows.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Process(command) => {
                let words: Vec<String> = command.iter().map(|word| format!("{word:?}")).collect();
                write!(f, "runs [{}] with your access", words.join(" "))
            },
            Self::Socket(path) => write!(f, "talks to the socket {}", printable(path)),
            Self::Source => f.write_str("built with Cargo, with your access"),
            Self::Prebuilt { .. } => f.write_str("prebuilt WebAssembly component"),
            Self::Native(settings) => write!(
                f,
                "replaces the app's built-in provider of this name, with settings {}",
                printable(&settings.to_string())
            ),
            Self::Static(file) => write!(f, "publishes {}, running nothing", printable(file)),
            Self::Broken(problem) => write!(f, "broken: {}", printable(problem)),
        }
    }
}

/// Whether `trusted` is `name`, or ends in a `*` that stands for the number
/// `name` ends in.
fn covers(trusted: &str, name: &str) -> bool {
    trusted == name
        || trusted
            .strip_suffix('*')
            .and_then(|start| name.strip_prefix(start))
            .is_some_and(|number| {
                !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())
            })
}
