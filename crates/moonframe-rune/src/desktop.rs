//! The main Rune window owns the shared workspace's desktop session.
//! Child windows enqueue requests through that workspace like other actions.
use {
    crate::Ui,
    moonframe_core::DesktopRequest,
    moonframe_providers::{ProviderOptions, desktop::Reply},
};

impl Ui {
    pub(super) fn install_desktop(&mut self, options: &ProviderOptions) {
        if let Some(host) = &options.desktop {
            let session = host.session(&mut self.shared.workspace_mut());
            self.desktop = Some(session);
        }
    }

    pub(super) fn desktop_request(&mut self, from: &str, request: DesktopRequest) -> bool {
        let Some(handle) = self.app.clone() else {
            return false;
        };
        // Even immediate errors post through Rune so replying cannot
        // re-enter a borrowed workspace. Posting never focuses a window.
        self.route_desktop(from, request, move |reply| {
            handle.update_if(move |ui, _| ui.desktop_reply(reply));
        });
        false
    }

    pub(crate) fn desktop_drop(
        &mut self,
        owner: &str,
        generation: u64,
        command: &str,
        files: &[std::path::PathBuf],
    ) {
        let (Some(session), Some(handle)) = (&mut self.desktop, self.app.clone()) else {
            return;
        };
        session.drop_files(
            &self.shared.workspace_mut(),
            owner,
            generation,
            command,
            files,
            move |reply| {
                handle.update_if(move |ui, _| ui.desktop_reply(reply));
            },
        );
    }

    pub(crate) fn unmount_desktop_owner(&mut self, owner: &str) {
        if let Some(session) = &mut self.desktop {
            session.unmount_owner(owner);
        }
    }

    fn route_desktop(
        &mut self,
        from: &str,
        request: DesktopRequest,
        post: impl Fn(Reply) + Send + Sync + 'static,
    ) {
        if let Some(session) = &mut self.desktop {
            session.request(&self.shared.workspace_mut(), from, request, post);
        }
    }

    fn desktop_reply(&self, reply: Reply) -> bool {
        if !reply.deliver(&mut self.shared.workspace_mut()) {
            return false;
        }
        self.changed_workspace();
        true
    }
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod wasm_tests;

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod tests {
    mod desktop_input;

    use {
        super::*,
        moonframe_core::{Data, SHELL},
        moonframe_providers::desktop::DesktopHost,
        std::{fs, sync::mpsc},
    };

    const PLAYER: &str = r#"
        return mod {
            desktop = { commands = { {
                id = "audio.play-object", title_key = "player.play", scope = "app",
                accepts = { kind = "audio", representation = "audio/wav" }, effect = "preview",
            } } },
            init = function() return { code = "initial" } end,
            update = function(state, msg)
                if msg.desktop then state.code = msg.desktop.code end
            end,
            view = function(state) return ui.text { state.code } end,
        }"#;

    #[test]
    fn only_the_configured_main_workspace_delivers_private_replies() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("main.luau");
        fs::write(&file, PLAYER).unwrap();
        let mut main = Ui::open(dir.path().to_owned(), None);
        main.install_desktop(&ProviderOptions::default());
        assert!(main.desktop.is_none());
        let host = DesktopHost::player(
            &main.workspace(),
            SHELL,
            |_, _, _| unreachable!(),
            |_, _, _, _| unreachable!(),
        )
        .unwrap();
        main.install_desktop(&ProviderOptions {
            desktop: Some(host),
            ..ProviderOptions::default()
        });
        let sibling = Ui::for_window(&main, "player");
        assert!(sibling.desktop.is_none());
        let request = DesktopRequest::Choose {
            request: "first".into(),
            ticket: "1.0".into(),
            command: "not.permitted".into(),
            generation: sibling.workspace().desktop_generation(SHELL).unwrap(),
        };
        let (post, replies) = mpsc::channel();
        main.route_desktop(SHELL, request, move |reply| post.send(reply).unwrap());
        let reply = replies.try_recv().unwrap();
        assert!(!sibling.others_changed());
        assert!(main.desktop_reply(reply.clone()));
        assert!(sibling.others_changed());
        assert_eq!(
            sibling.workspace().slot(SHELL).unwrap().state_field("code"),
            Some(Data::from("denied")),
        );
        fs::write(file, PLAYER.replace("initial", "reloaded")).unwrap();
        main.shared.workspace_mut().reload();
        assert!(!main.desktop_reply(reply));
        assert!(!sibling.others_changed());
    }

    #[test]
    fn rune_mod_window_unmount_cleans_up_transport_subscription_safely() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("main.luau"), PLAYER).unwrap();
        let mut main = Ui::open(dir.path().to_owned(), None);
        let host = DesktopHost::player(
            &main.workspace(),
            SHELL,
            |_, _, _| unreachable!(),
            |_, _, _, _| unreachable!(),
        )
        .unwrap();
        main.install_desktop(&ProviderOptions {
            desktop: Some(host),
            ..ProviderOptions::default()
        });
        // Unmounting a closed mod window is idempotent and never disturbs main state.
        main.unmount_desktop_owner("transport");
        assert!(main.desktop.is_some());
    }
}
