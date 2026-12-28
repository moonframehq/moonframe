//! `ui.machine`: the newest frame of a virtual machine's screen, fitted to
//! the box, over a quiet background until the first one arrives. It draws
//! in a live view of its own where the window keeps them, so a new frame
//! draws it alone. See `crate::machine` for the capture and the input.

use {
    super::{
        Cx, Draw, Painter, Place,
        extras::with_extras,
        pointer::Sender,
        styling::{LookExt as _, StyleExt as _},
    },
    crate::machine::{self, Setup, Status, Target, Told},
    gpui_kit::{component::ActiveTheme, *},
    moonframe_core::{Data, Machine, Part, with_fields},
    std::collections::BTreeMap,
};

/// How much of the background shows over the last frame of a stream that
/// is unavailable.
const DIMMED: f32 = 0.6;

impl<'w> Draw<'w> for Machine {
    fn draw(&'w self, painter: &mut Painter<'w, '_>, place: &Place<'w>, cx: Cx) -> AnyElement {
        let look = painter.look(Part::Machine, &self.look, false, place);
        let theme = cx.theme();
        let mut frame = div()
            .id(place.id())
            .relative()
            .flex()
            .items_center()
            .justify_center()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .bg(theme.secondary)
            .text_sm()
            .text_color(theme.muted_foreground)
            .look(&look, theme)
            .edges(look.base.border, &look.base, theme)
            .padded(&look.base.padding);
        match (self.width, self.height) {
            (None, None) => frame = frame.size_full().flex_1(),
            (width, height) => {
                if let Some(width) = width {
                    frame = frame.w(crate::zoom::px(width));
                }
                if let Some(height) = height {
                    frame = frame.h(crate::zoom::px(height));
                }
            },
        }
        if self.grow {
            frame = frame.flex_1();
        }
        let window = match painter.window {
            Some(window) if !painter.preview => window,
            // A preview shows what it is; it captures nothing.
            _ => {
                let frame = frame.child(format!("virtual machine `{}`", self.name));
                return with_extras(frame, &self.extras, painter, place, cx).into_any_element();
            },
        };
        let live = painter.live_view(place);
        machine::listen(cx);
        let key = format!("{window:?}/{}", place.path);
        let target = Target {
            name: self.name.clone(),
            host: self.host.clone(),
        };
        let focus = machine::drawn(
            &key,
            Setup {
                window,
                target: target.clone(),
                fps: self.fps,
                entity: live.unwrap_or_else(|| cx.entity_id()),
                control: self.control,
                fit: self.fit,
                layer: painter.layer,
            },
            cx,
        );
        let sender = Sender {
            app: cx.entity().downgrade(),
            owner: place.owner.to_owned(),
            to: self.to.clone(),
        };
        let background = look.base.background.map_or(theme.secondary, |color| {
            crate::color::ThemeColor::hsla(&color, theme)
        });
        frame = frame.child(screen(
            key.clone(),
            target,
            self.fit,
            self.status.clone(),
            sender,
            background,
        ));
        if self.control {
            frame = control(frame, &key, &focus).child(driving(&self.name, cx));
        }
        let element = with_extras(frame, &self.extras, painter, place, cx).into_any_element();
        painter.in_live_view(element, place)
    }
}

/// The frame, fitted, and the `status` message when the stream's changed.
fn screen(
    key: String,
    target: Target,
    fit: moonframe_core::MachineFit,
    status: Option<Data>,
    sender: Sender,
    background: Hsla,
) -> impl IntoElement {
    canvas(
        move |bounds, window, cx| {
            let visible = bounds.intersect(&window.content_mask().bounds);
            let shows = visible.size.width > px(0.) && visible.size.height > px(0.);
            let (snapshot, news) = machine::painted(&key, bounds, window.scale_factor(), shows)?;
            if let (Some(news), Some(msg)) = (news, status.clone()) {
                let msg = with_fields(&msg, fields(&news));
                let sender = sender.clone();
                // After the frame: the window is still drawing this one.
                window
                    .spawn(cx, async move |cx| {
                        let _ = cx.update(|window, cx| sender.send(msg, window, cx));
                    })
                    .detach();
            }
            Some(snapshot)
        },
        move |bounds, snapshot, window, cx| {
            let Some(snapshot) = snapshot else {
                return;
            };
            let Some(frame) = snapshot.frame else {
                return;
            };
            let size = (f32::from(bounds.size.width), f32::from(bounds.size.height));
            let Some(rect) = machine::placed(fit, snapshot.size, size) else {
                return;
            };
            machine::picture(&target, &frame, window, cx);
            let placed = Bounds {
                origin: bounds.origin + point(px(rect.x), px(rect.y)),
                size: gpui_kit::size(px(rect.width), px(rect.height)),
            };
            let _ = window.paint_image(bounds, placed, Corners::default(), frame, 0, false);
            if matches!(snapshot.status, Status::Unavailable(_)) {
                window.paint_quad(fill(bounds, background.opacity(DIMMED)));
            }
        },
    )
    .absolute()
    .inset_0()
}

/// What a `status` message adds.
fn fields(told: &Told) -> BTreeMap<String, Data> {
    let mut fields = BTreeMap::new();
    let state = match &told.status {
        Status::Connecting => "connecting",
        Status::Live => "live",
        Status::Unavailable(reason) => {
            fields.insert("reason".to_owned(), Data::from(reason.as_str()));
            "unavailable"
        },
    };
    fields.insert("state".to_owned(), Data::from(state));
    if told.status == Status::Live {
        fields.insert("width".to_owned(), Data::Integer(i64::from(told.size.0)));
        fields.insert("height".to_owned(), Data::Integer(i64::from(told.size.1)));
    }
    fields
}

/// What the host draws over every screen that takes input, whatever the
/// mod draws around it: an outline in the accent and a label naming the
/// machine, so no mod can pass a live guest off as part of the window.
fn driving(name: &str, cx: Cx) -> impl IntoElement {
    let theme = cx.theme();
    div()
        .absolute()
        .inset_0()
        .border_2()
        .border_color(theme.primary)
        .child(
            div()
                .absolute()
                .top_1()
                .left_1()
                .px_1p5()
                .rounded_sm()
                .bg(theme.primary)
                .text_xs()
                .text_color(theme.primary_foreground)
                .child(format!("Your clicks and keys go to {name}")),
        )
}

/// Hands the pointer, the wheel and (once clicked) the keys to the guest.
fn control(frame: Stateful<Div>, key: &str, focus: &FocusHandle) -> Stateful<Div> {
    let (down, up, moved, wheel) = (
        key.to_owned(),
        key.to_owned(),
        key.to_owned(),
        key.to_owned(),
    );
    let (right_down, right_up) = (key.to_owned(), key.to_owned());
    let (up_out, right_up_out) = (key.to_owned(), key.to_owned());
    let focus = focus.clone();
    let right_focus = focus.clone();
    frame
        .track_focus(&focus)
        .cursor(CursorStyle::Arrow)
        .on_mouse_down(MouseButton::Left, move |event, window, cx| {
            // Only a press on the guest's picture takes the keys.
            if machine::press(&down, event.position, false) {
                focus.focus(window, cx);
                cx.stop_propagation();
            }
        })
        .on_mouse_down(MouseButton::Right, move |event, window, cx| {
            // Only a press on the guest's picture takes the keys.
            if machine::press(&right_down, event.position, true) {
                right_focus.focus(window, cx);
                cx.stop_propagation();
            }
        })
        .on_mouse_up(MouseButton::Left, move |event, _, _| {
            machine::release(&up, event.position, event.click_count);
        })
        .on_mouse_up(MouseButton::Right, move |event, _, _| {
            machine::release(&right_up, event.position, event.click_count);
        })
        // A drag let go of outside the screen ends at its nearest edge; a
        // release with no press on it here does nothing.
        .on_mouse_up_out(MouseButton::Left, move |event, _, _| {
            machine::release(&up_out, event.position, event.click_count);
        })
        .on_mouse_up_out(MouseButton::Right, move |event, _, _| {
            machine::release(&right_up_out, event.position, event.click_count);
        })
        .on_mouse_move(move |event: &MouseMoveEvent, _, _| {
            if event.pressed_button.is_none() {
                machine::hover(&moved, event.position);
            }
        })
        .on_scroll(move |event: &ScrollEvent, _, cx| {
            let delta = event.delta.pixel_delta(px(machine::NOTCH));
            if machine::wheel(&wheel, event.position, delta) {
                cx.stop_propagation();
            }
        })
}
