//! The web view a drawing is edited in.

use {
    super::{assets, store::Store},
    crate::browser::{
        folder,
        native::{Native, confirm_download},
    },
    gpui_kit::{App, Window},
    std::{borrow::Cow, sync::Arc},
    wry::{
        NewWindowResponse, Rect, RequestAsyncResponder, WebViewBuilder,
        http::{Response, StatusCode},
    },
};

fn start() -> String {
    format!("{}/index.html", assets::ORIGIN)
}

fn response(found: Option<(&'static str, Vec<u8>)>) -> Response<Cow<'static, [u8]>> {
    let (status, (mime, body)) = match found {
        Some(found) => (StatusCode::OK, found),
        None => (StatusCode::NOT_FOUND, ("text/plain", Vec::new())),
    };
    let mut response = Response::builder()
        .status(status)
        .header("Content-Type", mime);
    for (name, value) in folder::headers_for(assets::ORIGIN) {
        response = response.header(name, value);
    }
    response
        .body(Cow::Owned(body))
        .unwrap_or_else(|_| Response::new(Cow::Owned(Vec::new())))
}

/// Answers on the main thread, where WebKit takes it.
fn answer(responder: RequestAsyncResponder, found: Option<(&'static str, Vec<u8>)>) {
    let response = response(found);
    dispatch2::DispatchQueue::main().exec_async(move || responder.respond(response));
}

/// The page of `store`'s drawing. Everything it is served is unpacked or
/// written out on the drawing's thread, and what it reports is read there.
pub(super) fn build(
    store: &Arc<Store>,
    window: &mut Window,
    cx: &mut App,
) -> Result<Native, String> {
    let (files, reports) = (store.clone(), store.clone());
    let builder = WebViewBuilder::new()
        .with_url(start())
        .with_visible(false)
        .with_focused(false)
        .with_bounds(Rect::default())
        .with_incognito(true)
        .with_asynchronous_custom_protocol(
            assets::SCHEME.to_owned(),
            move |_, request, responder| {
                let path = request.uri().path().to_owned();
                files.run(move |drawing| {
                    let found = if path == assets::SCENE {
                        Some(("text/javascript; charset=utf-8", drawing.scene()))
                    } else {
                        assets::file(&path)
                    };
                    answer(responder, found);
                });
            },
        )
        .with_ipc_handler(move |request| reports.report(request.into_body()))
        // Its own page, and a file it made being saved (a `blob:`).
        .with_navigation_handler(|url: String| url == start() || url.starts_with("blob:"))
        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
        // Export asks where to save, in the system's panel.
        .with_download_started_handler(|_, destination| confirm_download(destination));
    Native::build(builder, window, cx)
}
