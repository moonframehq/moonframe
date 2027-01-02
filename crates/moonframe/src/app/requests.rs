//! A mod's `app:` requests: each one carried out, or refused back to the
//! mod.

use super::*;

impl MoonframeApp {
    /// Native drops and Luau commands share the same deferred reply path.
    #[cfg(feature = "desktop")]
    pub(crate) fn desktop_replies(
        &mut self,
        cx: &mut Context<Self>,
        start: impl FnOnce(
            &mut moonframe_providers::desktop::DesktopSession,
            &Workspace,
            futures::channel::mpsc::UnboundedSender<moonframe_providers::desktop::Reply>,
        ),
    ) {
        use futures::StreamExt as _;
        let Some(session) = &mut self.desktop else {
            return;
        };
        let (post, mut replies) = futures::channel::mpsc::unbounded();
        start(session, &self.workspace, post);
        cx.spawn(async move |this, cx| {
            while let Some(reply) = replies.next().await {
                if this
                    .update(cx, |this, cx| {
                        if reply.deliver(&mut this.workspace) {
                            this.flush("app:desktop", cx);
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }

    /// Whether a mod may bring another app or window forward now
    /// (`app:open`, `app:web-window`, System Settings for `app:privacy`): a
    /// few times in a burst at most.
    pub(crate) fn may_open(&mut self) -> bool {
        self.alerts.may_open()
    }

    fn play(&mut self, from: &str, sound: &Sound) {
        let file = match sound {
            Sound::Chime => None,
            Sound::File(src) => {
                let Some(file) = self.mod_file(from, src, crate::alerts::MAX_SOUND_BYTES) else {
                    self.workspace.refuse(
                        from,
                        Error::new(format!(
                            "`app:sound`: no sound file `{src}` of at most 2 MiB in the app's folders"
                        )),
                    );
                    return;
                };
                Some(file)
            },
        };
        if let Err(problem) = self.alerts.play(file.as_deref()) {
            tracing::warn!("{from}: {problem}");
        }
    }

    /// Does one thing the mod `from` asked of the app.
    pub(super) fn request(
        &mut self,
        from: &str,
        request: Request,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_for_no_window(from, &request) {
            return;
        }
        match request {
            Request::Command(Command::Reload) => {
                // At most one a second, however mods ask.
                let now = std::time::Instant::now();
                if self
                    .requested_reload
                    .is_some_and(|at| now.duration_since(at) < Duration::from_secs(1))
                {
                    tracing::warn!(
                        "{from}: reloads asked for less than a second apart are ignored"
                    );
                    return;
                }
                self.requested_reload = Some(now);
                self.reload(cx);
            },
            Request::Command(command) => self.run(from, command, window, cx),
            Request::Appearance(appearance) => self.set_appearance(appearance, cx),
            Request::Sound(sound) => self.play(from, &sound),
            Request::Icon(icon) => self.show_icon(from, &icon),
            Request::Pick(pick) => self.pick(from, pick, cx),
            Request::PickBlock(request) => self.pick_block_request(from, request, window, cx),
            Request::Edit(edit) => {
                if let Err(problem) = self.inputs.edit(from, &edit, window, cx) {
                    self.workspace
                        .refuse(from, Error::new(format!("`app:edit`: {problem}")));
                }
            },
            Request::Window(request) => self.window_request(from, request, cx),
            Request::Guard(request) => self.guard_request(from, request, window, cx),
            Request::Awake(request) => self.awake_request(from, request, cx),
            Request::NowPlaying(info) => {
                #[cfg(all(feature = "video", target_os = "macos"))]
                crate::video::now_playing::update(self.main_window, from, info, cx);
                #[cfg(not(all(feature = "video", target_os = "macos")))]
                let _ = info;
            },
            #[cfg(not(feature = "desktop"))]
            Request::Desktop(_) => {},
            #[cfg(feature = "desktop")]
            Request::Desktop(request) => {
                self.desktop_replies(cx, |session, ws, post| {
                    session.request(ws, from, request, move |reply| {
                        let _ = post.unbounded_send(reply);
                    });
                });
            },
            Request::Launcher(request) => self.launcher_request(from, request, cx),
            Request::Dock(dock) => self.dock_request(from, &dock),
            Request::Record(record) => self.record_asked(from, record, cx),
            Request::Restart(name) => self.restart_provider(from, &name, cx),
            Request::AllowHttp(request) => self.allow_http(from, &request, cx),
            Request::AllowFiles(request) => self.allow_files(from, &request, cx),
            Request::Devtools(request) => self.devtools_request(from, request, cx),
            Request::Share(request) => self.share_request(from, request, window, cx),
            Request::Selection(request) => self.selection_request(from, request, cx),
            Request::Accessibility(request) => self.accessibility_request(from, request, cx),
            Request::Capture(request) => self.capture_request(from, request, cx),
            Request::Corner(request) => self.corner_request(from, request, cx),
            Request::StatusItem(request) => self.status_item_request(from, request, cx),
            Request::Hotkey(request) => self.hotkey_request(from, request, cx),
            Request::Page(request) => self.page_request(from, request, cx),
            Request::Pdf(request) => self.pdf_request(from, request, cx),
            Request::Privacy(request) => self.privacy_request(from, request, cx),
            // The workspace answers it before it gets here.
            Request::Chats(_) | Request::Show(_) | Request::Suggest(_) | Request::Trail(_) => {},
            #[cfg(any(feature = "acp", feature = "chat"))]
            Request::Answer(answer) => {
                let picture = answer.picture.as_deref().and_then(|path| {
                    let access = self.workspace.page_access(from).ok()?;
                    self.pictures.find(&access, path)
                });
                crate::agent_access::tools::answered(from, answer, picture);
            },
            #[cfg(any(feature = "acp", feature = "chat"))]
            Request::Brief(text) => self.brief_request(from, text),
            #[cfg(not(any(feature = "acp", feature = "chat")))]
            Request::Answer(_) | Request::Brief(_) => {},
            Request::Text(request) => self.text_request(from, request, cx),
            Request::WindowRestore(request) => self.window_restore(from, request, cx),
            Request::WindowState(request) => self.window_state(from, request, cx),
            Request::Grow(room) => {
                let style = self.workspace.stylesheet();
                growth::grow_within(window, room, |time| style.scaled(time), cx);
            },
            Request::Zoom(scale) => self.set_zoom(from, scale, cx),
            Request::WebWindow(url) => {
                if self.may_open() {
                    crate::browser::web_window(&url, cx);
                } else {
                    // Not the address: it may carry a sign-in token.
                    tracing::warn!("{from}: `app:web-window` asked too often; not opened");
                }
            },
            Request::Update(asked) => self.update_request(from, asked, cx),
            Request::Variants(asked) => self.variants_request(from, asked, window, cx),
            Request::Open(url) => {
                if self.may_open() {
                    cx.open_url(&url);
                } else {
                    tracing::warn!("{from}: `app:open` asked too often; {url} not opened");
                }
            },
            Request::Notify(notification) => self.notify_request(from, notification, cx),
            Request::AskToNotify => self.ask_to_notify(from),
            Request::Theme { light, dark } => {
                if let Err(problem) = self.set_themes(light.as_deref(), dark.as_deref(), cx) {
                    self.workspace
                        .refuse(from, Error::new(format!("`app:theme`: {problem}")));
                }
            },
        }
    }
}
