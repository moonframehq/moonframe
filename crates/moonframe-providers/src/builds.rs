//! Apps whose agents write windows for the user, such as Simple.

use {crate::Capabilities, moonframe_core::Roots};

/// Whether the app's `chat` provider lets an agent write its own window
/// (`[settings] builds = true`). `capabilities` are the host's, which the
/// provider may ask for.
pub fn agents_build(roots: &Roots, capabilities: &Capabilities) -> bool {
    chat_settings(roots, capabilities).is_some_and(|settings| settings["builds"] == true)
}

/// The `[settings]` of the app's `chat` provider, if it has one that reads.
pub fn chat_settings(roots: &Roots, capabilities: &Capabilities) -> Option<serde_json::Value> {
    let (_, manifest) = crate::discover_with(roots, capabilities).remove("chat")?;
    Some(manifest.ok()?.settings)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        super::*,
        crate::{Caller, HostCapability},
        std::fs,
    };

    struct Accounts;
    impl HostCapability for Accounts {
        fn call(&self, _: &Caller, _: &str, args: &str) -> Result<String, String> {
            Ok(args.to_owned())
        }
    }

    fn app(manifest: &str) -> (tempfile::TempDir, Roots) {
        let dir = tempfile::tempdir().unwrap();
        let chat = dir.path().join("providers/chat");
        fs::create_dir_all(&chat).unwrap();
        fs::write(chat.join("provider.toml"), manifest).unwrap();
        let roots = Roots::from(dir.path());
        (dir, roots)
    }

    #[test]
    fn only_a_chat_that_builds_does() {
        let none = Capabilities::default();
        let (_dir, roots) = app("kind = 'native'\n[settings]\nbuilds = true\n");
        assert!(agents_build(&roots, &none));
        let (_dir, roots) = app("kind = 'native'\n");
        assert!(!agents_build(&roots, &none));
    }

    #[test]
    fn a_chat_that_asks_for_a_capability_of_the_host_s_is_read() {
        let mut host = Capabilities::default();
        host.capability("acme.accounts", Accounts).unwrap();
        let (_dir, roots) =
            app("kind = 'native'\ncapabilities = ['acme.accounts']\n[settings]\nbuilds = true\n");
        assert!(agents_build(&roots, &host));
    }
}
