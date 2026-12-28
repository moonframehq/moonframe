//! A `ui.input`'s `drop`: files let go over its text reach the mod with the
//! place they were let go at, which a caret shows while they are over it.

use {
    super::pointer::Sender,
    crate::{app::MoonframeApp, input::Editor},
    gpui_kit::{component::ActiveTheme as _, *},
    moonframe_core::{Data, Input},
    std::{cell::Cell, rc::Rc},
};

/// The width of the caret that shows where the files would land.
const CARET: f32 = 2.;

/// What a field that takes files needs to say so.
pub(super) struct FieldDrop {
    pub(super) app: WeakEntity<MoonframeApp>,
    pub(super) owner: String,
    pub(super) input: Rc<Input>,
    pub(super) msg: Data,
    pub(super) editor: Editor,
}

impl FieldDrop {
    /// `frame` around `body` and its editor, taking files. `key` names the
    /// field.
    pub(super) fn attach(
        self,
        frame: Stateful<Div>,
        body: Div,
        key: &str,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        // Where files are over the field, from one frame to the next.
        let over = window
            .use_keyed_state(
                SharedString::from(format!("input/{key}/drop")),
                cx,
                |_, _| Rc::new(Cell::new(None::<Point<Pixels>>)),
            )
            .read(cx)
            .clone();
        let caret = caret(
            self.editor.clone(),
            self.input.clone(),
            over.clone(),
            cx.theme().primary,
        );
        let body = body.child(self.editor.element()).child(caret);
        let moved = over.clone();
        let sender = Sender {
            app: self.app,
            owner: self.owner,
            to: self.input.to.clone(),
        };
        let (msg, editor, input) = (self.msg, self.editor, self.input);
        frame
            .on_drag_move::<ExternalPaths>(move |event, window, cx| {
                // It hears every move in the window.
                let at = event.event.position;
                moved.set(event.bounds.contains(&at).then_some(at));
                // After a key press nothing is hovered, so nothing takes a
                // drop, until the pointer moves; GPUI does not count a file
                // drag's moves as that. Send the first again as one.
                if window.last_input_was_keyboard() {
                    let movement = event.event.clone();
                    window.defer(cx, move |window, cx| {
                        if window.last_input_was_keyboard() && cx.has_active_drag() {
                            window.dispatch_event(PlatformInput::MouseMove(movement), cx);
                        }
                    });
                }
            })
            .on_drop(move |paths: &ExternalPaths, window, cx| {
                over.set(None);
                let paths = paths.paths();
                if paths.is_empty() {
                    return;
                }
                let at = landing(&editor, &input, window.mouse_position(), cx);
                editor.focus_at(at, window, cx);
                // A slow drive can hold up finding them, so that is done off
                // this thread, and the mod told once they are its to show.
                let paths = paths.to_vec();
                let found = cx.background_spawn(async move {
                    let real = super::images::find_grants(&paths);
                    (paths, real)
                });
                let (msg, editor, sender) = (msg.clone(), editor.clone(), sender.clone());
                let (input, before) = (input.clone(), editor.value(cx));
                window
                    .spawn(cx, async move |cx| {
                        let (paths, real) = found.await;
                        let _ = cx.update(|window, cx| {
                            super::images::grant_resolved(&sender.owner, real);
                            // Where the caret is by then: the text may have
                            // been typed in since, and its marks with it.
                            let text = editor.value(cx);
                            let mut at = editor.selection(cx).end;
                            if text == before {
                                at = input.drop_offset(&text, at);
                            }
                            editor.select(at..at, cx);
                            let msg = Input::drop_message(&msg, &text, at, &paths);
                            sender.send(msg, window, cx);
                        });
                    })
                    .detach();
            })
            .child(body)
            .into_any_element()
    }
}

/// The byte of the field's text that files at `position` land at.
fn landing(editor: &Editor, input: &Input, position: Point<Pixels>, cx: &App) -> usize {
    input.drop_offset(&editor.value(cx), editor.offset_at(position, cx))
}

/// The caret under the files at `over`, painted over the field's text.
fn caret(
    editor: Editor,
    input: Rc<Input>,
    over: Rc<Cell<Option<Point<Pixels>>>>,
    color: Hsla,
) -> impl IntoElement {
    div().absolute().inset_0().child(
        canvas(
            |_, _, _| {},
            move |_, (), window, cx| {
                if !cx.has_active_drag() {
                    // It ended elsewhere, or left the window.
                    over.set(None);
                }
                let Some(at) = over.get() else {
                    return;
                };
                let offset = landing(&editor, &input, at, cx);
                if let Some(caret) = editor.caret_bounds(offset, cx) {
                    let size = size(px(CARET), caret.size.height);
                    window.paint_quad(fill(Bounds::new(caret.origin, size), color));
                }
            },
        )
        .size_full(),
    )
}
