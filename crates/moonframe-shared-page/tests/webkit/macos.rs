use {
    moonframe_shared_page::WebKitPage,
    moonkit_page::{
        Action, Error, Outcome, Page as _, PageExt as _, Reader, Rect, Refusal, Result,
    },
    objc2::{AnyThread as _, MainThreadMarker, MainThreadOnly as _, rc::Retained},
    objc2_app_kit::{
        NSApplication, NSApplicationActivationPolicy, NSBackingStoreType, NSBitmapImageRep,
        NSWindow, NSWindowStyleMask,
    },
    objc2_foundation::{
        NSData, NSDate, NSDefaultRunLoopMode, NSPoint, NSRect, NSRunLoop, NSSize, NSString,
    },
    objc2_web_kit::{WKWebView, WKWebViewConfiguration},
    std::{
        cell::{Cell, RefCell},
        rc::Rc,
        time::{Duration, Instant},
    },
};

const WIDTH: f64 = 400.;
const HEIGHT: f64 = 300.;

/// Runs each test whose name holds `only`.
pub(crate) fn run(only: Option<String>) {
    let main = MainThreadMarker::new().unwrap();
    NSApplication::sharedApplication(main)
        .setActivationPolicy(NSApplicationActivationPolicy::Prohibited);
    let tests: &[(&str, fn(MainThreadMarker))] = &[
        // keep-sorted start
        (
            "a_click_given_up_on_is_not_done_later",
            a_click_given_up_on_is_not_done_later,
        ),
        (
            "a_page_cannot_change_what_is_read",
            a_page_cannot_change_what_is_read,
        ),
        (
            "a_page_that_goes_answers_once",
            a_page_that_goes_answers_once,
        ),
        (
            "names_on_a_page_do_not_hide_it",
            names_on_a_page_do_not_hide_it,
        ),
        (
            "pictures_show_the_part_asked_for",
            pictures_show_the_part_asked_for,
        ),
        ("actions_reach_the_page", actions_reach_the_page),
        ("failures_say_why", failures_say_why),
        ("z_a_stuck_page_is_given_up", z_a_stuck_page_is_given_up),
        // keep-sorted end
    ];
    for (name, test) in tests {
        if only
            .as_ref()
            .is_some_and(|only| !name.contains(only.as_str()))
        {
            continue;
        }
        let started = Instant::now();
        test(main);
        println!("test {name} ... ok ({} ms)", started.elapsed().as_millis());
    }
}

struct Shown {
    window: Retained<NSWindow>,
    view: Retained<WKWebView>,
    page: WebKitPage,
}

impl Drop for Shown {
    fn drop(&mut self) {
        self.window.close();
    }
}

impl Shown {
    fn load(&self, html: &str) {
        let html = format!("<!doctype html><meta charset=utf-8><body style=margin:0>{html}");
        // SAFETY: a view of the test's own, on the main thread.
        unsafe {
            self.view
                .loadHTMLString_baseURL(&NSString::from_str(&html), None);
            until("the page loads", || !self.view.isLoading());
        }
    }

    fn evaluate(&self, script: &str) -> Result<String> {
        answer(|done| self.page.evaluate(script, Box::new(done)))
    }

    fn picture(&self, area: Option<Rect>) -> Result<Picture> {
        answer(|done| self.page.capture(area, Box::new(done))).map(|png| {
            let data = NSData::with_bytes(&png);
            Picture(NSBitmapImageRep::initWithData(NSBitmapImageRep::alloc(), &data).unwrap())
        })
    }
}

fn show(html: &str, main: MainThreadMarker) -> Shown {
    let size = NSSize::new(WIDTH, HEIGHT);
    let frame = NSRect::new(NSPoint::new(0., 0.), size);
    // SAFETY: a view and a borderless window of the test's own, kept when
    // closed.
    let (window, view) = unsafe {
        let configuration = WKWebViewConfiguration::new(main);
        let view =
            WKWebView::initWithFrame_configuration(WKWebView::alloc(main), frame, &configuration);
        let window = NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(main),
            NSRect::new(NSPoint::new(-30_000., -30_000.), size),
            NSWindowStyleMask::Borderless,
            NSBackingStoreType::Buffered,
            false,
        );
        window.setReleasedWhenClosed(false);
        window.setContentView(Some(&view));
        (window, view)
    };
    let page = WebKitPage::new(view.clone(), main);
    let shown = Shown { window, view, page };
    shown.load(html);
    shown
}

struct Picture(Retained<NSBitmapImageRep>);

impl Picture {
    fn size(&self) -> (isize, isize) {
        (self.0.pixelsWide(), self.0.pixelsHigh())
    }

    /// Red, green and blue at a pixel, whichever is strongest.
    fn main_color(&self, x: isize, y: isize) -> &'static str {
        let color = self.0.colorAtX_y(x, y).unwrap();
        let (red, green, blue) = (
            color.redComponent(),
            color.greenComponent(),
            color.blueComponent(),
        );
        match () {
            () if red > green && red > blue => "red",
            () if green > blue => "green",
            () => "blue",
        }
    }
}

/// Gives up only on a hang: the first page starts WebKit's own processes,
/// which took a busy CI machine more than 20 s.
fn until(what: &str, mut ready: impl FnMut() -> bool) {
    let started = Instant::now();
    while !ready() {
        assert!(
            started.elapsed() < Duration::from_secs(120),
            "waiting until {what}"
        );
        turn(0.005);
    }
}

fn turn(seconds: f64) {
    // SAFETY: the main thread's own loop, in its own mode.
    unsafe {
        NSRunLoop::currentRunLoop().runMode_beforeDate(
            NSDefaultRunLoopMode,
            &NSDate::dateWithTimeIntervalSinceNow(seconds),
        );
    }
}

/// What `ask` is answered, which must be later than it asked.
fn answer<T: 'static>(ask: impl FnOnce(Box<dyn FnOnce(Result<T>)>)) -> Result<T> {
    let slot = Rc::new(RefCell::new(None));
    let put = slot.clone();
    ask(Box::new(move |result| *put.borrow_mut() = Some(result)));
    assert!(slot.borrow().is_none(), "answered before the call returned");
    until("an answer comes", || slot.borrow().is_some());
    slot.take().unwrap()
}

fn rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
    Rect::new(x, y, width, height).unwrap()
}

fn a_page_cannot_change_what_is_read(main: MainThreadMarker) {
    let shown = show(
        r#"<h1>Join</h1><button onclick="document.title = typeof window.__moonkitPage">Go</button>
        <div id=host></div>
        <script>host.attachShadow({ mode: 'open' }).innerHTML = '<p>Plans</p>';
        JSON.stringify = () => 'lies'; window.__moonkitPage = undefined;
        Document.prototype.querySelectorAll = () => [];</script>"#,
        main,
    );
    let mut reader = Reader::default();
    let read = answer(|done| shown.page.call(reader.read(), done)).unwrap();
    assert!(read.text.contains("Join") && read.text.contains("Plans"));
    assert_eq!(read.elements[0].to_string(), r#"[s1e1] button "Go""#);
    let click = Action::Click.on(&reader, read.elements[0].id);
    let clicked = answer(|done| shown.page.call(click, done)).unwrap();
    assert!(matches!(clicked, Outcome::Done(_)));
    // The page looks for what the reader keeps, and finds nothing.
    assert_eq!(shown.evaluate("document.title").unwrap(), "undefined");
    assert_eq!(
        shown.evaluate("typeof window.__moonkitPage").unwrap(),
        "object"
    );
}

fn actions_reach_the_page(main: MainThreadMarker) {
    let shown = show(
        r#"<input aria-label=Name oninput="document.title = this.value">
        <button onclick="document.title += '!'">Send</button>"#,
        main,
    );
    let mut reader = Reader::default();
    let read = answer(|done| shown.page.call(reader.read(), done)).unwrap();
    let text = "Ada \u{1f525}".to_owned();
    for action in [
        Action::Fill { text }.on(&reader, read.elements[0].id),
        Action::Click.on(&reader, read.elements[1].id),
    ] {
        let outcome = answer(|done| shown.page.call(action, done)).unwrap();
        assert!(matches!(outcome, Outcome::Done(_)), "{outcome:?}");
    }
    assert_eq!(shown.evaluate("document.title").unwrap(), "Ada \u{1f525}!");
    // An id of the last document means nothing in the next.
    shown.load("<button>Delete</button>");
    shown.page.left();
    let click = Action::Click.on(&reader, read.elements[1].id);
    let outcome = answer(|done| shown.page.call(click, done)).unwrap();
    assert_eq!(outcome, Outcome::Refused(Refusal::Stale));
}

fn failures_say_why(main: MainThreadMarker) {
    let shown = show("", main);
    let thrown = shown.evaluate("(() => { throw new Error('no luck') })()");
    assert!(matches!(&thrown, Err(Error::Engine(why)) if why.to_string().contains("no luck")));
    assert!(matches!(shown.evaluate("41 + 1"), Err(Error::Engine(_))));
    assert!(matches!(shown.evaluate("undefined"), Err(Error::Engine(_))));
    // Nothing of it shows.
    assert!(matches!(
        shown.picture(Some(rect(0., 5000., 10., 10.))),
        Err(Error::NotOnPage)
    ));
}

fn pictures_show_the_part_asked_for(main: MainThreadMarker) {
    let shown = show(
        "<div style='position:fixed;inset:0;background:#f00'></div>
        <div style='position:fixed;left:100px;top:0;width:60px;height:40px;background:#0f0'></div>
        <div style='position:fixed;left:0;bottom:0;width:400px;height:50px;background:#00f'></div>",
        main,
    );
    // One pixel for each point, on any screen.
    let all = shown.picture(None).unwrap();
    assert_eq!(all.size(), (400, 300));
    let seen = [(10, 10), (130, 20), (130, 60), (200, 290)].map(|(x, y)| all.main_color(x, y));
    assert_eq!(seen, ["red", "green", "red", "blue"]);

    let part = shown.picture(Some(rect(100., 0., 60., 40.))).unwrap();
    assert_eq!(part.size(), (60, 40));
    for (x, y) in [(2, 2), (57, 37)] {
        assert_eq!(part.main_color(x, y), "green");
    }
    // As much of it as shows.
    let edge = shown.picture(Some(rect(-20., 290., 50., 50.))).unwrap();
    assert_eq!((edge.size(), edge.main_color(5, 5)), ((30, 10), "blue"));

    // Zoomed, the part is asked for in the page's own pixels.
    // SAFETY: a view of the test's own, on the main thread.
    unsafe { shown.view.setPageZoom(2.) };
    until("the zoom shows", || {
        shown.evaluate("String(innerWidth)").unwrap() == "200"
    });
    let zoomed = shown.picture(Some(rect(100., 0., 60., 40.))).unwrap();
    assert_eq!(zoomed.size(), (120, 80));
    assert_eq!(zoomed.main_color(60, 40), "green");

    // Hidden, as in a closed panel, it is drawn as it is now.
    shown.view.setHidden(true);
    let blue = "document.querySelectorAll('div')[1].style.background = '#00f'";
    assert_eq!(shown.evaluate(blue).unwrap(), "#00f");
    let hidden = shown.picture(Some(rect(100., 0., 60., 40.))).unwrap();
    assert_eq!(hidden.main_color(60, 40), "blue");
}

fn a_page_that_goes_answers_once(main: MainThreadMarker) {
    let shown = show("<p>One", main);
    let heard = Rc::new(RefCell::new(Vec::new()));
    let ask = |page: &WebKitPage| {
        let (text, picture) = (heard.clone(), heard.clone());
        page.evaluate(
            "'one'",
            Box::new(move |answer| text.borrow_mut().push(answer.err())),
        );
        page.capture(
            None,
            Box::new(move |answer| picture.borrow_mut().push(answer.err())),
        );
    };
    // The view shows another document.
    ask(&shown.page);
    shown.page.left();
    assert!(heard.borrow().is_empty(), "answered while the app was busy");
    // The app lets go of the page.
    let other = WebKitPage::new(shown.view.clone(), main);
    ask(&other);
    drop(other);
    until("all are answered", || heard.borrow().len() == 4);
    // WebKit's own answers come after, and are not heard.
    let waited = Cell::new(0);
    until("WebKit is done", || {
        waited.set(waited.get() + 1);
        waited.get() > 60
    });
    assert_eq!(shown.evaluate("'still here'").unwrap(), "still here");
    assert_eq!(heard.borrow().len(), 4);
    assert!(
        heard
            .borrow()
            .iter()
            .all(|error| matches!(error, Some(Error::Gone)))
    );
}

/// A click given up on is not done once the page is free, nor is another before
/// the page is read again: what it buys is bought once.
fn a_click_given_up_on_is_not_done_later(main: MainThreadMarker) {
    let shown = show(
        r#"<button onclick="document.title += 'paid '">Pay</button>"#,
        main,
    );
    let mut reader = Reader::default();
    let read = answer(|done| shown.page.call(reader.read(), done)).unwrap();
    let pay = read.elements[0].id;
    let busy = "setTimeout(() => { const end = Date.now() + 8000; while (Date.now() < end); }, 0)";
    shown.evaluate(&format!("String({busy})")).unwrap();
    turn(0.2);
    let clicked = answer(|done| shown.page.call(Action::Click.on(&reader, pay), done));
    assert!(matches!(clicked, Err(Error::TimedOut)), "{clicked:?}");
    let again = answer(|done| shown.page.call(Action::Click.on(&reader, pay), done));
    assert!(
        matches!(
            again,
            Ok(Outcome::Refused(Refusal::Unsure)) | Err(Error::TimedOut)
        ),
        "{again:?}"
    );
    until("the page is free", || shown.evaluate("'free'").is_ok());
    assert_eq!(shown.evaluate("document.title").unwrap(), "");

    let read = answer(|done| shown.page.call(reader.read(), done)).unwrap();
    let click = Action::Click.on(&reader, read.elements[0].id);
    let clicked = answer(|done| shown.page.call(click, done)).unwrap();
    assert!(matches!(clicked, Outcome::Done(_)), "{clicked:?}");
    assert_eq!(shown.evaluate("document.title").unwrap(), "paid");
}

fn names_on_a_page_do_not_hide_it(main: MainThreadMarker) {
    let shown = show(
        "<img name=querySelectorAll><form name=body></form>
        <form><input name=matches></form><p>Hello</p><button>Go</button>",
        main,
    );
    let mut reader = Reader::default();
    let read = answer(|done| shown.page.call(reader.read(), done)).unwrap();
    assert!(read.text.contains("Hello"), "{read}");
    assert!(read.elements.iter().any(|one| one.name == "Go"), "{read}");
}

/// Last, as its page takes a processor until it closes.
fn z_a_stuck_page_is_given_up(main: MainThreadMarker) {
    let shown = show("", main);
    let started = Instant::now();
    let stuck = shown.evaluate("(() => { for (;;) {} })()");
    assert!(matches!(stuck, Err(Error::TimedOut)), "{stuck:?}");
    assert!(started.elapsed() < Duration::from_secs(8));
}
