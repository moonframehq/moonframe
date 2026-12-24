//! The web view itself: a page of a folder, under a folder app's policy
//! ([`folder`]), on a scheme of its own.

use {
    super::store::{Store, Told},
    crate::browser::{
        folder::{self, Answer, Gate, storage},
        native::{Native, confirm_download},
    },
    gpui_kit::{App, Window},
    std::{borrow::Cow, sync::Arc},
    wry::{NewWindowResponse, Rect, RequestAsyncResponder, WebViewBuilder, http::Response},
};

/// The scheme pages are served through. Their keys are their own to undo
/// with (`browser::keys`).
pub(crate) const SCHEME: &str = "moonframe-web-view";
const ORIGIN: &str = "moonframe-web-view://page";
/// The host's script, which a page includes to talk to its mod.
const SCRIPT: &str = "/moonframe.js";

/// Says, on the probe page alone, what origin the page got ([`Gate`]).
const PROBE: &str = r#"if (location.pathname === "/.moonframe-probe") window.ipc.postMessage(
  window.origin === "null" ? '{"opaque":true}' : JSON.stringify({ unboxed: String(window.origin) }));"#;

/// The page a folder opens on.
pub(super) fn start() -> String {
    format!("{ORIGIN}/index.html")
}

/// Whether a page may go to `url`: another of its folder, or a file it made
/// being saved (a `blob:`).
fn navigable(url: &str) -> bool {
    url.starts_with("blob:")
        || url
            .strip_prefix(ORIGIN)
            .is_some_and(|rest| rest.starts_with('/'))
}

/// Answers on the main thread, where WebKit takes it.
fn respond(responder: RequestAsyncResponder, answer: Answer) {
    let mut response = Response::builder()
        .status(answer.status)
        .header("Content-Type", answer.mime);
    for (name, value) in folder::headers_for(ORIGIN) {
        response = response.header(name, value);
    }
    let response: Response<Cow<'static, [u8]>> = response
        .body(Cow::Owned(answer.body))
        .unwrap_or_else(|_| Response::new(Cow::Owned(Vec::new())));
    dispatch2::DispatchQueue::main().exec_async(move || responder.respond(response));
}

/// The page of `store`. Its files are read on the store's thread, and what
/// it reports is read there.
pub(super) fn build(
    store: &Arc<Store>,
    window: &mut Window,
    cx: &mut App,
) -> Result<Native, String> {
    let (files, reports) = (store.clone(), store.clone());
    let gate = Arc::new(Gate::new());
    let serving = gate.clone();
    // Folder apps' `localStorage`, which these pages have no script for.
    let nothing = storage::Keeper::new(None);
    let builder = WebViewBuilder::new()
        .with_url(format!("{ORIGIN}{}", folder::PROBE_PATH))
        .with_visible(false)
        .with_focused(false)
        .with_bounds(Rect::default())
        .with_incognito(true)
        .with_initialization_script_for_main_only(PROBE, true)
        .with_asynchronous_custom_protocol(SCHEME.to_owned(), move |_, request, responder| {
            let method = request.method().as_str().to_owned();
            let path = request.uri().path().to_owned();
            let (gate, nothing) = (serving.clone(), nothing.clone());
            files.run(move |kept| {
                let answer = if path == SCRIPT && gate.verified() {
                    Answer {
                        status: 200,
                        mime: "text/javascript; charset=utf-8",
                        body: kept.script(),
                    }
                } else {
                    gate.serve(kept.root(), &nothing, &method, &path)
                };
                respond(responder, answer);
            });
        })
        .with_ipc_handler(move |request| {
            let body = request.into_body();
            match storage::probe(&body) {
                Some(storage::Probe::Opaque) => {
                    if gate.verify() {
                        reports.tell(Told::Verified);
                    }
                },
                Some(storage::Probe::Unboxed(origin)) => {
                    let why = format!("it did not run in an opaque origin ({origin})");
                    if gate.refuse(&why) {
                        reports.tell(Told::Failed(why));
                    }
                },
                None => reports.report(body),
            }
        })
        .with_navigation_handler(|url: String| navigable(&url))
        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
        // What a page exports asks where to be saved, in the system's panel.
        .with_download_started_handler(|_, destination| confirm_download(destination));
    Native::build(builder, window, cx)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_stays_in_its_folder() {
        assert!(navigable(&start()));
        assert!(navigable("blob:null/1"));
        for url in [
            "https://acme.example",
            "file:///etc/passwd",
            "moonframe-web-view://page.evil/index.html",
            "moonframe-app://app/index.html",
            "about:blank",
        ] {
            assert!(!navigable(url), "{url}");
        }
    }
}
