//! An element's tooltip, right-click and copy, and the tooltip it shows.

use {
    super::{
        Cx, Painter, Place,
        styling::{LookExt as _, StyleExt as _},
    },
    gpui_kit::{component::ActiveTheme, *},
    moonframe_core::{Extras, Look, Part, Resolved, TransitionKind},
};

/// An element's tooltip, right-click and copy, on the element that draws it.
pub(super) fn with_extras<'w, E: StatefulInteractiveElement + Styled>(
    mut element: E,
    extras: &Extras,
    painter: &Painter<'w, '_>,
    place: &Place<'w>,
    cx: Cx,
) -> E {
    if let Some(text) = &extras.copy {
        let text = text.clone();
        element = element.cursor_pointer().on_click(move |_, _, cx| {
            if super::hold::ends() {
                return;
            }
            cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
        });
    }
    if let Some(action) = &extras.context {
        element = element.on_mouse_down(MouseButton::Right, place.context(action, cx));
    }
    if let Some(text) = &extras.tooltip {
        let look = painter.look(Part::Tooltip, &Look::default(), false, place);
        // The rule's delay (`delay`, or its transition's) is how long the
        // pointer rests before the tooltip shows; else GPUI's own wait.
        let transition = look.base.transition;
        let wait = look.base.delay.or(transition
            .map(|transition| transition.delay)
            .filter(|delay| !delay.is_zero()));
        if let Some(wait) = wait {
            element = element.tooltip_show_delay(wait);
        }
        // Read durations already run at `animation_speed`.
        let motion = transition.filter(|transition| {
            transition.kind != TransitionKind::None && !transition.duration.is_zero()
        });
        let text = SharedString::from(text.clone());
        element = element.tooltip(move |_, cx| {
            let tip = Tip {
                text: text.clone(),
                look: look.clone(),
                motion,
            };
            cx.new(|_| tip).into()
        });
    }
    element
}

/// How far a sliding tooltip rises into place, in pixels.
const TIP_RISE: f32 = 4.;

/// How strong a tooltip's lines after the first are: a note under it, in
/// any color the `tooltip` rule gives the text.
const NOTE: f32 = 0.6;

/// A tooltip's words: its first line, and the note under it, if any.
fn lines(text: &SharedString) -> (SharedString, Option<SharedString>) {
    match text.split_once('\n') {
        Some((first, note)) => (
            first.to_owned().into(),
            Some(note.to_owned().into()).filter(|note: &SharedString| !note.trim().is_empty()),
        ),
        None => (text.clone(), None),
    }
}

/// A tooltip's content, styled by the `tooltip` rule, and eased in by its
/// `transition` as it shows: faded, risen a little, or both.
struct Tip {
    text: SharedString,
    look: Resolved,
    /// How it eases in, `None` when it shows at once.
    motion: Option<moonframe_core::Transition>,
}

impl Render for Tip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (first, note) = lines(&self.text);
        let tip = div()
            .id("tooltip")
            .px_2()
            .py_1()
            .rounded(theme.radius)
            .border_1()
            .border_color(theme.border)
            .bg(theme.popover)
            .text_color(theme.popover_foreground)
            .text_xs()
            .shadow_md()
            .look(&self.look, theme)
            .edges(self.look.base.border, &self.look.base, theme)
            .padded(&self.look.base.padding)
            .child(first)
            .children(note.map(|note| div().opacity(NOTE).child(note)));
        let Some(transition) = self.motion else {
            return tip.into_any_element();
        };
        let opacity = self.look.base.opacity.unwrap_or(1.0);
        let curve = transition.curve;
        let kind = transition.kind;
        tip.relative()
            .with_animation(
                "tooltip-in",
                Animation::new(transition.duration).with_easing(move |time| curve.at(time)),
                move |tip, amount| {
                    let tip = match kind {
                        TransitionKind::Slide | TransitionKind::SlideFade => {
                            tip.top(px(TIP_RISE * (1.0 - amount)))
                        },
                        _ => tip,
                    };
                    match kind {
                        TransitionKind::Fade | TransitionKind::SlideFade => {
                            tip.opacity(opacity * amount)
                        },
                        _ => tip,
                    }
                },
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{SharedString, lines};

    #[test]
    fn a_tooltips_first_line_is_its_text_and_the_rest_a_note() {
        let split = |text: &'static str| lines(&SharedString::from(text));
        assert_eq!(split("Share"), ("Share".into(), None));
        assert_eq!(
            split("Plans your trips\nResting"),
            ("Plans your trips".into(), Some("Resting".into()))
        );
        assert_eq!(split("Share\n"), ("Share".into(), None));
    }
}
