#![allow(unsafe_code, reason = "WebKit and AppKit calls; see each SAFETY")]

use {
    crate::waiting::Waiting,
    block2::RcBlock,
    dispatch2::{DispatchQoS, DispatchQueue, DispatchTime, GlobalQueueIdentifier, MainThreadBound},
    moonkit_page::{Abilities, Done, Error, Page, Rect, Result, Scripts},
    objc2::{
        AnyThread as _, MainThreadMarker,
        rc::{Retained, autoreleasepool},
        runtime::AnyObject,
    },
    objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep, NSImage, NSScreen},
    objc2_core_graphics::CGImage,
    objc2_foundation::{
        NSDictionary, NSError, NSNumber, NSPoint, NSRect, NSSize, NSString, ns_string,
    },
    objc2_web_kit::{
        WKContentWorld, WKErrorCode, WKErrorDomain, WKSnapshotConfiguration, WKWebView,
    },
    std::{ptr, time::Duration},
};

/// The longest a script may take: one that a page keeps waiting is given up.
const EVALUATING: Duration = Duration::from_secs(5);
/// The longest a picture may take: WebKit may never draw a page that is on no
/// screen.
const PICTURING: Duration = Duration::from_secs(10);

/// A `WKWebView` as a [`Page`].
///
/// Its scripts run in a world of their own, which the page can't see. Pictures
/// have one pixel for each point of the view, whatever the screen, and are
/// encoded off the main thread.
///
/// The app tells it when the view shows another document ([`Self::left`]);
/// dropping it answers what still waits.
pub struct WebKitPage {
    view: Retained<WKWebView>,
    world: Retained<WKContentWorld>,
    main: MainThreadMarker,
    scripts: Waiting<String>,
    pictures: Waiting<Vec<u8>>,
}

impl WebKitPage {
    #[must_use]
    pub fn new(view: Retained<WKWebView>, main: MainThreadMarker) -> Self {
        // SAFETY: a name, on the main thread.
        let world = unsafe { WKContentWorld::worldWithName(ns_string!("moonframe-page"), main) };
        Self {
            view,
            world,
            main,
            scripts: Waiting::default(),
            pictures: Waiting::default(),
        }
    }

    /// The view shows another document: what was asked of the last one is
    /// answered with [`Error::Gone`].
    pub fn left(&self) {
        gone(&self.scripts, self.main);
        gone(&self.pictures, self.main);
    }

    /// `area` of the page in the view's points, as much of it as shows.
    fn shown(&self, area: Option<Rect>) -> Option<NSRect> {
        let all = self.view.bounds().size;
        // SAFETY: a property read, on the main thread.
        let zoom = unsafe { self.view.pageZoom() };
        let (left, top, right, bottom) = area.map_or((0., 0., all.width, all.height), |area| {
            (
                (area.x() * zoom).max(0.),
                (area.y() * zoom).max(0.),
                ((area.x() + area.width()) * zoom).min(all.width),
                ((area.y() + area.height()) * zoom).min(all.height),
            )
        });
        (right - left >= 1. && bottom - top >= 1.).then(|| {
            NSRect::new(
                NSPoint::new(left, top),
                NSSize::new(right - left, bottom - top),
            )
        })
    }
}

impl Page for WebKitPage {
    fn abilities(&self) -> Abilities {
        Abilities {
            pictures: true,
            scripts: Scripts::Isolated,
        }
    }

    fn evaluate(&self, script: &str, done: Done<String>) {
        let (waiting, main) = (self.scripts.clone(), self.main);
        let id = wait(&waiting, done, EVALUATING, main);
        let heard = RcBlock::new(move |value: *mut AnyObject, error: *mut NSError| {
            // SAFETY: WebKit passes a valid value or error, or null.
            let (value, error) = unsafe { (value.as_ref(), error.as_ref()) };
            let text = value.and_then(|value| value.downcast_ref::<NSString>());
            answer(&waiting, id, main, match (text, error) {
                (Some(text), _) => Ok(text.to_string()),
                (None, Some(error)) => Err(failure(error)),
                (None, None) => Err(Error::Engine("the script's value is not a string".into())),
            });
        });
        // SAFETY: a script, the main frame, this page's own world, and a block
        // WebKit calls on the main thread.
        unsafe {
            self.view
                .evaluateJavaScript_inFrame_inContentWorld_completionHandler(
                    &NSString::from_str(script),
                    None,
                    &self.world,
                    Some(&heard),
                );
        }
    }

    fn capture(&self, area: Option<Rect>, done: Done<Vec<u8>>) {
        let (waiting, main) = (self.pictures.clone(), self.main);
        let id = wait(&waiting, done, PICTURING, main);
        let Some(shown) = self.shown(area) else {
            return answer(&waiting, id, main, Err(Error::NotOnPage));
        };
        let taken = RcBlock::new(move |image: *mut NSImage, error: *mut NSError| {
            // SAFETY: WebKit passes a valid picture or error, or null.
            let (image, error) = unsafe { (image.as_ref(), error.as_ref()) };
            // SAFETY: no rectangle and no hints: the picture whole, as it is.
            let image = image.and_then(|image| unsafe {
                image.CGImageForProposedRect_context_hints(ptr::null_mut(), None, None)
            });
            match image {
                Some(image) => encode(image, waiting.clone(), id, main),
                None => {
                    let error = error
                        .map_or_else(|| Error::Engine("WebKit took no picture".into()), failure);
                    answer(&waiting, id, main, Err(error));
                },
            }
        });
        // WebKit counts the width in the screen's points: the main screen's
        // for a view in no window.
        let scale = self
            .view
            .window()
            .map(|window| window.backingScaleFactor())
            .or_else(|| Some(NSScreen::mainScreen(self.main)?.backingScaleFactor()))
            .unwrap_or(1.);
        // SAFETY: a fresh configuration, and a block WebKit calls on the main
        // thread.
        unsafe {
            let how = WKSnapshotConfiguration::new(main);
            how.setRect(shown);
            how.setSnapshotWidth(Some(&NSNumber::new_f64(shown.size.width / scale)));
            self.view
                .takeSnapshotWithConfiguration_completionHandler(Some(&how), &taken);
        }
    }
}

impl Drop for WebKitPage {
    fn drop(&mut self) {
        self.left();
    }
}

/// Keeps `done` until it is answered, for `limit` at most.
fn wait<T: 'static>(
    waiting: &Waiting<T>,
    done: Done<T>,
    limit: Duration,
    main: MainThreadMarker,
) -> u64 {
    let id = waiting.add(done);
    let late = MainThreadBound::new(waiting.clone(), main);
    let when = DispatchTime::try_from(limit).unwrap_or(DispatchTime::NOW);
    let _ = DispatchQueue::main().after(when, move || {
        let Some(main) = MainThreadMarker::new() else {
            return;
        };
        answer(&late.into_inner(main), id, main, Err(Error::TimedOut));
    });
    id
}

/// Answers the call `id`, unless something else did.
fn answer<T: 'static>(waiting: &Waiting<T>, id: u64, main: MainThreadMarker, result: Result<T>) {
    if let Some(done) = waiting.take(id) {
        later(main, move || done(result));
    }
}

fn gone<T: 'static>(waiting: &Waiting<T>, main: MainThreadMarker) {
    let calls = waiting.take_all();
    if calls.is_empty() {
        return;
    }
    later(main, move || {
        for done in calls {
            done(Err(Error::Gone));
        }
    });
}

/// Answers `done` with `error`, later, as a [`Page`] promises: for an app with
/// no view to ask. Off the main thread, where no page is and nothing may run
/// later, it answers at once.
pub fn refuse<T: 'static>(done: Done<T>, error: Error) {
    let Some(main) = MainThreadMarker::new() else {
        return done(Err(error));
    };
    later(main, move || done(Err(error)));
}

/// Runs `then` on a later turn of the main thread: whoever asked may be in the
/// middle of something, such as dropping the page.
fn later(main: MainThreadMarker, then: impl FnOnce() + 'static) {
    let then = MainThreadBound::new(then, main);
    DispatchQueue::main().exec_async(move || {
        if let Some(main) = MainThreadMarker::new() {
            then.into_inner(main)();
        }
    });
}

/// Makes `image` a PNG on another thread, and answers with it.
fn encode(image: Retained<CGImage>, waiting: Waiting<Vec<u8>>, id: u64, main: MainThreadMarker) {
    let waiting = MainThreadBound::new(waiting, main);
    let queue = GlobalQueueIdentifier::QualityOfService(DispatchQoS::UserInitiated);
    DispatchQueue::global_queue(queue).exec_async(move || {
        let png = autoreleasepool(|_| png(&image));
        DispatchQueue::main().exec_async(move || {
            let Some(main) = MainThreadMarker::new() else {
                return;
            };
            let png = png.ok_or_else(|| Error::Engine("the picture made no PNG".into()));
            answer(&waiting.into_inner(main), id, main, png);
        });
    });
}

fn png(image: &CGImage) -> Option<Vec<u8>> {
    let bitmap = NSBitmapImageRep::initWithCGImage(NSBitmapImageRep::alloc(), image);
    // SAFETY: AppKit's PNG type, with no properties.
    let data = unsafe {
        bitmap.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new())
    }?;
    Some(data.to_vec())
}

fn failure(error: &NSError) -> Error {
    // SAFETY: WebKit's own constant.
    let webkit = *error.domain() == *unsafe { WKErrorDomain };
    let code = WKErrorCode(error.code());
    if webkit
        && (code == WKErrorCode::WebContentProcessTerminated
            || code == WKErrorCode::WebViewInvalidated)
    {
        return Error::Gone;
    }
    // What a script threw says more than "an exception occurred".
    let thrown = error
        .userInfo()
        .objectForKey(ns_string!("WKJavaScriptExceptionMessage"))
        .and_then(|thrown| Some(thrown.downcast_ref::<NSString>()?.to_string()));
    Error::Engine(
        thrown
            .unwrap_or_else(|| error.localizedDescription().to_string())
            .into(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_off_the_main_thread_is_heard() {
        let refused = std::thread::spawn(|| {
            let (tell, heard) = std::sync::mpsc::channel();
            refuse::<()>(
                Box::new(move |answer| {
                    let _ = tell.send(answer);
                }),
                Error::Unsupported,
            );
            heard.try_recv()
        });
        assert!(matches!(refused.join(), Ok(Ok(Err(Error::Unsupported)))));
    }
}
