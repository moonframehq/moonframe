//! An agent's question, in its own chat while that shows and over the window
//! once it does not.

use {
    super::*,
    crate::question::{ARMS, Question},
    futures::channel::oneshot::Receiver,
    moonframe_core::Data,
};

/// A shell with the chat of `window-3`: `leave` shows another, `low` and
/// `thin` leave it less room than a question needs.
const SHELL: &str = r#"
local app_question = use "app-question"
return mod {
	init = function() return { log = "", chat = true, low = false, thin = false, veil = false, down = false } end,
	update = function(state, msg)
		if msg == "leave" then state.chat = not state.chat
		elseif msg == "low" then state.low = not state.low
		elseif msg == "thin" then state.thin = true
		elseif msg == "down" then state.down = true
		elseif msg == "veil" then state.veil = true
		else logged(state, msg) end
	end,
	view = function(state, app)
		local q = app.question
		local here = state.chat and q and q.window == "window-3"
		return shell(state, ui.column { grow = true,
			ui.column { class = "chat", width = if state.thin then 160 else 500, height = if state.low then 60 else 400, scroll = state.low,
				ui.column { height = if state.down then 60 else 0, shrink = false },
				here and ui.column { class = "place", shrink = false, app_question { question = q } } },
			ui.overlay { open = state.veil, place = "center", dismiss = "veiled",
				content = ui.column { class = "veil", width = 900, height = 900, ui.button { "Play", msg = "play" } } },
			ui.row { class = "else", width = 80, ui.button { "Else", msg = "else" } },
		})
	end,
}"#;

fn asking(cx: &mut TestAppContext) -> Window<'_> {
    open_with(cx, folder(SHELL), crate::launch::built_in_views())
}

fn ask(window: &mut Window<'_>, who: &'static str) -> Receiver<usize> {
    let app = window.app.clone();
    let answer = window.cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            let question = Question::new("bot", "Delete it?", "For good.", &["Allow", "No"]);
            question.ask_in_chat(who, app, window, cx)
        })
    });
    window.settle();
    answer
}

fn send(window: &mut Window<'_>, msg: &str) {
    let app = window.app.clone();
    app.update(window.cx, |app, cx| app.deliver("shell", msg.into(), cx));
    window.settle();
}

fn over(window: &mut Window<'_>) -> bool {
    window.cx.update(|window, _| window.has_active_prompt())
}

fn arm(window: &mut Window<'_>) {
    window.cx.executor().advance_clock(ARMS);
    window.settle();
}

fn told(window: &mut Window<'_>) -> bool {
    let app = window.app.clone();
    app.read_with(window.cx, |app, _| {
        !matches!(app.workspace.host_value("question"), None | Some(Data::Nil))
    })
}

#[gpui_kit::test]
fn it_is_asked_and_answered_in_the_chat_the_window_still_in_use(cx: &mut TestAppContext) {
    let mut window = asking(cx);
    let mut answer = ask(&mut window, "window-3");
    assert!(!over(&mut window) && window.shows("question"));
    // Its place is as tall as it is.
    let (card, place) = (window.bounds("question"), window.bounds("place"));
    assert!((card.size.height - place.size.height).abs() <= px(1.));
    // Neither the keyboard nor the rest of the window is taken.
    window.keys("escape");
    window.click("else");
    assert!(window.log().contains("else"), "{}", window.log());
    // Not agreed to by a click meant for what was there before.
    window.click("question-answer-0");
    assert_eq!(answer.try_recv().unwrap(), None);
    arm(&mut window);
    window.click("question-answer-0");
    assert_eq!(answer.try_recv().unwrap(), Some(0));
    assert!(!window.shows("question") && !told(&mut window));

    // Another can be asked after it.
    let mut answer = ask(&mut window, "window-3");
    window.click("question-answer-1");
    assert_eq!(answer.try_recv().unwrap(), Some(1));
}

#[gpui_kit::test]
fn it_goes_over_the_window_as_the_user_leaves_the_chat(cx: &mut TestAppContext) {
    let mut window = asking(cx);
    let mut answer = ask(&mut window, "window-3");
    arm(&mut window);
    send(&mut window, "leave");
    assert!(over(&mut window) && window.shows("question"));
    assert!(!told(&mut window));
    // There it has to be read first too.
    window.click("question-answer-0");
    assert_eq!(answer.try_recv().unwrap(), None);
    // And there it stays, once.
    send(&mut window, "leave");
    assert!(over(&mut window) && !window.shows("place"));
    arm(&mut window);
    window.click("question-answer-0");
    assert_eq!(answer.try_recv().unwrap(), Some(0));
    assert!(!over(&mut window));
}

#[gpui_kit::test]
fn one_whose_chat_does_not_show_it_whole_is_over_the_window(cx: &mut TestAppContext) {
    let mut window = asking(cx);
    for who in ["", "window-4"] {
        let mut answer = ask(&mut window, who);
        assert!(over(&mut window), "{who}");
        window.keys("escape");
        assert_eq!(answer.try_recv().unwrap(), Some(1), "{who}");
    }
    for room in ["low", "thin"] {
        send(&mut window, room);
        let mut answer = ask(&mut window, "window-3");
        assert!(over(&mut window), "{room}");
        window.keys("escape");
        assert_eq!(answer.try_recv().unwrap(), Some(1), "{room}");
        if room == "low" {
            send(&mut window, room);
        }
    }
}

#[gpui_kit::test]
fn nothing_a_mod_draws_covers_it(cx: &mut TestAppContext) {
    let mut window = asking(cx);
    send(&mut window, "veil");
    assert!(window.shows("veil"));
    let mut answer = ask(&mut window, "window-3");
    assert!(!over(&mut window));
    arm(&mut window);
    // The click lands on the card, not on what is drawn over its place.
    window.click("question-answer-0");
    assert_eq!(answer.try_recv().unwrap(), Some(0));
    assert!(!window.log().contains("veiled"), "{}", window.log());
}

#[gpui_kit::test]
fn it_is_agreed_to_only_once_it_stayed_in_sight(cx: &mut TestAppContext) {
    let mut window = asking(cx);
    let mut answer = ask(&mut window, "window-3");
    arm(&mut window);
    // Under another prompt it was not.
    let mut other = ask(&mut window, "");
    assert!(over(&mut window));
    arm(&mut window);
    window.keys("escape");
    assert_eq!(other.try_recv().unwrap(), Some(1));
    assert!(!over(&mut window));
    window.click("question-answer-0");
    assert_eq!(answer.try_recv().unwrap(), None);
    arm(&mut window);
    // Nor did it stay where the pointer was.
    let was = window.bounds("question").origin.y;
    send(&mut window, "down");
    assert!(window.bounds("question").origin.y - was >= px(50.));
    window.click("question-answer-0");
    assert_eq!(answer.try_recv().unwrap(), None);
    arm(&mut window);
    window.click("question-answer-0");
    assert_eq!(answer.try_recv().unwrap(), Some(0));
}

#[gpui_kit::test]
fn over_the_window_it_waits_again_as_that_is_resized(cx: &mut TestAppContext) {
    let mut window = asking(cx);
    let mut answer = ask(&mut window, "");
    arm(&mut window);
    let was = window.bounds("question").origin;
    window
        .cx
        .simulate_resize(gpui_kit::size(px(1000.), px(720.)));
    window.settle();
    assert_ne!(window.bounds("question").origin, was);
    window.click("question-answer-0");
    assert_eq!(answer.try_recv().unwrap(), None);
    arm(&mut window);
    window.click("question-answer-0");
    assert_eq!(answer.try_recv().unwrap(), Some(0));
}
