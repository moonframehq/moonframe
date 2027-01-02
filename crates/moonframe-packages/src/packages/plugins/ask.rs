//! What a plugin asks to do beyond Luau in the app's window, as the user
//! reads it: each with a short name, a picture and all it means.

mod native;

use {
    super::super::{Contents, DRAWN, contents::Provider, permissions, printable},
    std::fmt,
};

/// One thing a plugin asks to do, safe to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ask {
    /// Its short name: "Read your chats". The host's own words, never the
    /// plugin's.
    pub title: &'static str,
    /// The bundled icon that stands for it.
    pub icon: &'static str,
    /// What it means, whole: nobody agrees to a title alone.
    pub what: String,
}

impl Ask {
    fn new((title, icon): (&'static str, &'static str), what: String) -> Self {
        Self { title, icon, what }
    }
}

impl fmt::Display for Ask {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.what)
    }
}

/// The title and icon of what a provider does as it runs.
fn running(how: &Provider) -> (&'static str, &'static str) {
    match how {
        Provider::Process(_) => ("Run a program", "terminal"),
        Provider::Socket(_) => ("Talk to another program", "link"),
        Provider::Source => ("Build and run its own code", "code"),
        Provider::Native(_) => ("Change a part of the app", "layers"),
        Provider::Prebuilt { .. } | Provider::Static(_) | Provider::Broken(_) => {
            ("Run a part of its own", "code")
        },
    }
}

/// The title and icon of the capability `name`.
fn capability(name: &str) -> (&'static str, &'static str) {
    match name {
        "http" => ("Use the internet", "globe"),
        "tcp" => ("Connect to other computers", "globe"),
        "exec" => ("Run programs", "terminal"),
        "files" => ("Read files you pick", "file-text"),
        "moonframe.page" => ("Load web pages", "globe"),
        "moonframe.view" => ("Use the app for you", "mouse-pointer-click"),
        _ => ("Use a part of the app", "layers"),
    }
}

/// What `contents` asks to do.
pub(in super::super) fn asks(contents: &Contents, writers: &[String]) -> Vec<Ask> {
    // In words of their own, first: they are what most plugins that ask for
    // anything ask for.
    let permissions = contents.parts().flat_map(|(from, part)| {
        part.permissions.iter().map(move |(name, what)| {
            let what = match from {
                Some(from) => format!("{}: {what}", printable(from)),
                None => what.clone(),
            };
            Ask::new(permissions::looks(name), what)
        })
    });
    let runs = contents.parts().flat_map(|(from, part)| {
        part.trusted()
            .flat_map(move |(provider, how)| running_asks(from, provider, how))
    });
    let binaries = contents
        .prebuilt_notices()
        .map(|what| Ask::new(("Run precompiled WebAssembly", "code"), what));
    let (_, replaces) = contents.privileged(writers);
    let replaces = replaces.into_iter().map(|name| {
        let looks = ("Replace a part of the app", "layers");
        Ask::new(looks, replacing(&name))
    });
    let capabilities = contents.parts().flat_map(|(_, part)| {
        part.asks.iter().flat_map(|(provider, asks)| {
            asks.iter().map(move |(name, what)| {
                let what = format!("{}: {}", printable(provider), printable(what));
                Ask::new(capability(name), what)
            })
        })
    });
    permissions
        .chain(runs)
        .chain(binaries)
        .chain(replaces)
        .chain(capabilities)
        .collect()
}

/// What a trusted provider asks to do, in one or more plain-English rows.
fn running_asks(from: Option<&str>, provider: &str, how: &Provider) -> Vec<Ask> {
    if let Provider::Native(settings) = how {
        return native::asks(from, provider, settings);
    }
    let name = match from {
        Some(from) => format!("{} (in {})", printable(provider), printable(from)),
        None => printable(provider),
    };
    vec![Ask::new(running(how), format!("{name}: {how}"))]
}

/// What taking the place of `name`, one of [`Contents::privileged`]'s, means.
fn replacing(name: &str) -> String {
    if let Some(name) = name.strip_prefix(DRAWN) {
        return format!(
            "components/{name}: takes the place of a component the app draws, and can do \
             all the app itself can, such as use the accounts you signed in to"
        );
    }
    if name.starts_with("components/") {
        let what = match name {
            "components/agent-chat" | "components/specialist-library" => {
                "read local skills and manage your specialists"
            },
            "components/feed-reader" => "follow feeds for you, at any web address",
            _ => "know where you are",
        };
        return format!("{name}: takes the place of a component the app trusts to {what}");
    }
    format!(
        "{name}: takes the place of a mod the app trusts to start agents, save files, \
         commit and push, read sign-ins, or know where you are"
    )
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {super::*, std::fs};

    #[test]
    fn each_ask_has_a_name_of_its_kind_and_all_it_means() {
        let dir = tempfile::tempdir().unwrap();
        let write = |path: &str, text: &str| {
            let path = dir.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        write("mods/a/main.luau", "return mod {}");
        write(
            "moonframe.toml",
            "[plugin]\npermissions = ['chats.keep', 'chats.start']\n",
        );
        // Providers are read by name, so each line is under its own title.
        write(
            "providers/a/provider.toml",
            "kind = 'socket'\nsocket = '/tmp/a'\n",
        );
        write(
            "providers/b/provider.toml",
            "kind = 'process'\ncommand = ['./run']\n",
        );
        let contents = Contents::read(dir.path(), "a").unwrap();
        let asks = asks(&contents, &["a".to_owned()]);
        let titles: Vec<&str> = asks.iter().map(|ask| ask.title).collect();
        assert_eq!(titles, [
            "Start chats",
            "Keep chats",
            "Talk to another program",
            "Run a program",
            "Replace a part of the app",
        ]);
        assert!(asks[2].what.contains("/tmp/a"), "{asks:?}");
        assert!(asks[3].what.contains("./run"), "{asks:?}");
    }
}
