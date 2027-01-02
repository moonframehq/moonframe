//! One ephemeral view per visible result. Unlike a package web view it
//! has no IPC handler, storage shim, filesystem protocol or mod bridge.

use {
    crate::{
        browser::{native::Native, page_frame},
        hosted::{HostView, Registry, ViewInit},
    },
    futures::channel::oneshot,
    gpui_kit::{component::ActiveTheme as _, *},
    moonframe_core::Data,
    std::rc::Rc,
    wry::{NewWindowResponse, Rect, WebViewBuilder},
};

pub(super) fn register(views: &mut Registry) {
    views.insert("mcp-app", |init: &ViewInit, _, _| Slot {
        owner: init.owner().to_owned(),
        props: init.props().clone(),
    });
}

struct Slot {
    owner: String,
    props: Data,
}

impl HostView for Slot {
    fn set_props(&mut self, props: &Data, _: &mut Context<Self>) {
        self.props = props.clone();
    }
}

impl Render for Slot {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let prop = |key| {
            self.props
                .get(key)
                .and_then(Data::as_str)
                .unwrap_or_default()
        };
        let (chat, id) = (prop("window"), prop("result"));
        // Hosted slots are cached even when hidden. Key the web process to
        // consecutive draws instead, so closing or switching drops it.
        window.use_keyed_state(
            SharedString::from(format!("mcp-{chat}-{id}")),
            cx,
            |window, cx| {
                Live::open(
                    self.owner.clone(),
                    chat.to_owned(),
                    id.to_owned(),
                    window,
                    cx,
                )
            },
        )
    }
}

#[derive(Default)]
struct Live {
    page: Option<Rc<Native>>,
    error: Option<String>,
}

impl Live {
    fn open(
        owner: String,
        chat: String,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let read = cx
            .background_executor()
            .spawn(async move { moonframe_mcp_servers::app_document(&owner, &chat, &id) });
        cx.spawn_in(window, async move |this, cx| {
            let Some(html) = read.await else {
                let _ = this.update(cx, |view, cx| {
                    view.error = Some("This result is no longer available.".to_owned());
                    cx.notify();
                });
                return;
            };
            let (send, receive) = oneshot::channel();
            let built = this.update_in(cx, |_, window, cx| {
                let builder = WebViewBuilder::new()
                    .with_visible(false)
                    .with_focused(false)
                    .with_bounds(Rect::default())
                    .with_incognito(true)
                    .with_devtools(false)
                    .with_initialization_script_for_main_only(include_str!("mcp_app.js"), false)
                    .with_navigation_handler(|url| {
                        matches!(url.as_str(), "about:blank" | "about:srcdoc")
                    })
                    .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
                    .with_download_started_handler(|_, _| false);
                match Native::build(builder, window, cx) {
                    Ok(native) => native.seal_app(move |result| {
                        let _ = send.send(result);
                    }),
                    Err(error) => {
                        let _ = send.send(Err(error));
                    },
                }
            });
            if built.is_err() {
                return;
            }
            let result = receive.await;
            let _ = this.update(cx, |view, cx| {
                if let Ok(Ok(native)) = result {
                    native.set_dark(cx.theme().is_dark());
                    native.load_html(&html);
                    view.page = Some(Rc::new(native));
                } else {
                    view.error = Some("Unable to start an isolated web view.".to_owned());
                }
                cx.notify();
            });
        })
        .detach();
        Self::default()
    }
}

impl Render for Live {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(page) = &self.page
            && let Some(frame) = page_frame(page, cx)
        {
            return frame.into_any_element();
        }
        div()
            .size_full()
            .p_3()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child(
                self.error
                    .clone()
                    .unwrap_or_else(|| "Opening sandbox…".to_owned()),
            )
            .into_any_element()
    }
}
