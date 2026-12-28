//! Where the guest's screen lies in a `ui.machine`'s box, and how pointer
//! positions, wheel turns and keys become the guest's.

use {super::command::MOST_NOTCHES, moonframe_core::MachineFit};

/// A rectangle in the box's own units, from its top-left corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Rect {
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) width: f32,
    pub(crate) height: f32,
}

/// Where a `screen` (guest pixels) is drawn in a box of `size`, centered:
/// `contain` shows all of it with bars, `cover` fills the box and crops.
pub(crate) fn placed(fit: MachineFit, screen: (u32, u32), size: (f32, f32)) -> Option<Rect> {
    let (sw, sh) = (screen.0 as f32, screen.1 as f32);
    if sw <= 0. || sh <= 0. || size.0 <= 0. || size.1 <= 0. {
        return None;
    }
    let (across, down) = (size.0 / sw, size.1 / sh);
    let scale = match fit {
        MachineFit::Contain => across.min(down),
        MachineFit::Cover => across.max(down),
    };
    let (width, height) = (sw * scale, sh * scale);
    Some(Rect {
        x: (size.0 - width) / 2.,
        y: (size.1 - height) / 2.,
        width,
        height,
    })
}

/// A box a machine is drawn in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Drawn {
    pub(crate) fit: MachineFit,
    /// In the display's own pixels.
    pub(crate) size: (f32, f32),
}

/// The size a picture of `screen` needs to be sharp in the largest of
/// `boxes`: never more than the guest's own, which is all there is.
pub(crate) fn largest(boxes: &[Drawn], screen: (u32, u32)) -> (u32, u32) {
    let widest = boxes
        .iter()
        .filter_map(|drawn| placed(drawn.fit, screen, drawn.size))
        .max_by(|a, b| a.width.total_cmp(&b.width));
    let Some(rect) = widest else {
        return screen;
    };
    let side = |drawn: f32, most: u32| (drawn.round() as u32).clamp(1, most.max(1));
    (side(rect.width, screen.0), side(rect.height, screen.1))
}

/// The guest pixel under `point` (in the box's units, from its corner), or
/// `None` in the bars around the screen or outside the box.
pub(crate) fn guest_pixel(
    fit: MachineFit,
    screen: (u32, u32),
    size: (f32, f32),
    point: (f32, f32),
) -> Option<(u32, u32)> {
    let rect = placed(fit, screen, size)?;
    let inside_box = (0.0..size.0).contains(&point.0) && (0.0..size.1).contains(&point.1);
    let (u, v) = (
        (point.0 - rect.x) / rect.width,
        (point.1 - rect.y) / rect.height,
    );
    if !inside_box || !(0.0..1.0).contains(&u) || !(0.0..1.0).contains(&v) {
        return None;
    }
    let pixel = |fraction: f32, across: u32| ((fraction * across as f32) as u32).min(across - 1);
    Some((pixel(u, screen.0), pixel(v, screen.1)))
}

/// The guest pixel nearest `point`, on the picture's edge when `point` is
/// off it: where a drag let go of past the picture ends.
pub(crate) fn nearest_pixel(
    fit: MachineFit,
    screen: (u32, u32),
    size: (f32, f32),
    point: (f32, f32),
) -> Option<(u32, u32)> {
    let rect = placed(fit, screen, size)?;
    let u = ((point.0 - rect.x) / rect.width).clamp(0.0, 1.0);
    let v = ((point.1 - rect.y) / rect.height).clamp(0.0, 1.0);
    let pixel = |fraction: f32, across: u32| ((fraction * across as f32) as u32).min(across - 1);
    Some((pixel(u, screen.0), pixel(v, screen.1)))
}

/// Pixels of scrolling that make one wheel notch.
pub(crate) const NOTCH: f32 = 40.;
/// Lines GPUI gives for one notch of a wheel: three on Linux and Windows;
/// macOS counts its own, about one for a slow turn.
const NOTCH_LINES: f32 = if cfg!(target_os = "macos") {
    1.
} else {
    3.
};
/// The height of a line of scrolling, so that a notch turned here is one
/// notch in the guest.
pub(crate) const LINE: f32 = NOTCH / NOTCH_LINES;

/// Whole notches in `pixels` of scrolling, and what is left for the next
/// turn; positive is down or right. A wheel's lines are [`LINE`] each.
pub(crate) fn notches(pixels: f32) -> (i32, f32) {
    let whole = (pixels / NOTCH).trunc();
    let clamped = (whole as i32).clamp(-MOST_NOTCHES, MOST_NOTCHES);
    (clamped, pixels - whole * NOTCH)
}

/// What a key press does in the guest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Press {
    // keep-sorted start
    /// A key with its modifiers, as `sheprd machine key` spells it.
    Key(String),
    /// Text to type.
    Text(String),
    // keep-sorted end
}

/// The modifiers held with a key.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Held {
    pub(crate) cmd: bool,
    pub(crate) control: bool,
    pub(crate) alt: bool,
    pub(crate) shift: bool,
    pub(crate) function: bool,
}

/// Keys GPUI names that `sheprd` names otherwise.
const RENAMED: &[(&str, &str)] = &[("enter", "return"), ("esc", "escape")];

/// Keys that are always pressed, never typed, whatever text they make.
const NAMED: &[&str] = &[
    "backspace",
    "delete",
    "down",
    "end",
    "enter",
    "escape",
    "home",
    "insert",
    "left",
    "pagedown",
    "pageup",
    "return",
    "right",
    "tab",
    "up",
];

/// What pressing `key` (GPUI's name) with `held`, making `text`, does in
/// the guest: printable text with at most shift (or option, which makes
/// characters) is typed, the rest pressed.
pub(crate) fn press(key: &str, text: Option<&str>, held: Held) -> Option<Press> {
    if key.is_empty() {
        return None;
    }
    let named = NAMED.contains(&key) || (key.len() > 1 && key.starts_with('f'));
    if let Some(text) = text.filter(|text| !text.is_empty() && !text.chars().any(char::is_control))
        && !named
        && !held.cmd
        && !held.control
        && !held.function
    {
        return Some(Press::Text(text.to_owned()));
    }
    let name = RENAMED
        .iter()
        .find(|(from, _)| *from == key)
        .map_or(key, |(_, to)| *to);
    let mut spelled: Vec<&str> = [
        (held.cmd, "cmd"),
        (held.control, "control"),
        (held.alt, "option"),
        (held.shift, "shift"),
        (held.function, "fn"),
    ]
    .into_iter()
    .filter_map(|(on, name)| on.then_some(name))
    .collect();
    spelled.push(name);
    Some(Press::Key(spelled.join("+")))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    const SCREEN: (u32, u32) = (2000, 1000);

    #[test]
    fn contain_letterboxes_and_cover_crops() {
        let contain = placed(MachineFit::Contain, SCREEN, (400., 400.)).unwrap();
        assert_eq!(contain, Rect {
            x: 0.,
            y: 100.,
            width: 400.,
            height: 200.
        });
        let cover = placed(MachineFit::Cover, SCREEN, (400., 400.)).unwrap();
        assert_eq!(cover, Rect {
            x: -200.,
            y: 0.,
            width: 800.,
            height: 400.
        });
        assert_eq!(placed(MachineFit::Contain, (0, 10), (10., 10.)), None);
    }

    #[test]
    fn a_point_off_the_picture_is_its_nearest_edge() {
        let size = (400., 400.);
        // In the bar above the letterboxed picture, and past its corner.
        assert_eq!(
            nearest_pixel(MachineFit::Contain, SCREEN, size, (200., 20.)),
            Some((1000, 0))
        );
        assert_eq!(
            nearest_pixel(MachineFit::Contain, SCREEN, size, (900., 900.)),
            Some((1999, 999))
        );
        // On it, the same pixel as under it.
        assert_eq!(
            nearest_pixel(MachineFit::Contain, SCREEN, size, (100., 150.)),
            guest_pixel(MachineFit::Contain, SCREEN, size, (100., 150.))
        );
    }

    #[test]
    fn a_point_in_the_box_is_a_guest_pixel_and_the_bars_are_nothing() {
        let size = (400., 400.);
        assert_eq!(
            guest_pixel(MachineFit::Contain, SCREEN, size, (0., 100.)),
            Some((0, 0))
        );
        assert_eq!(
            guest_pixel(MachineFit::Contain, SCREEN, size, (200., 200.)),
            Some((1000, 500))
        );
        assert_eq!(
            guest_pixel(MachineFit::Contain, SCREEN, size, (399.9, 299.9)),
            Some((1999, 999))
        );
        // The bars above and below the screen.
        assert_eq!(
            guest_pixel(MachineFit::Contain, SCREEN, size, (200., 50.)),
            None
        );
        assert_eq!(
            guest_pixel(MachineFit::Contain, SCREEN, size, (200., 300.)),
            None
        );
        // Cropped: the box's left edge is a quarter across the screen.
        assert_eq!(
            guest_pixel(MachineFit::Cover, SCREEN, size, (0., 0.)),
            Some((500, 0))
        );
        assert_eq!(
            guest_pixel(MachineFit::Cover, SCREEN, size, (-1., 0.)),
            None
        );
    }

    #[test]
    fn scrolling_turns_whole_notches_and_keeps_the_rest() {
        assert_eq!(notches(0.), (0, 0.));
        assert_eq!(notches(100.), (2, 20.));
        assert_eq!(notches(LINE * NOTCH_LINES).0, 1);
        assert_eq!(notches(-LINE * NOTCH_LINES).0, -1);
        assert_eq!(notches(-90.), (-2, -10.));
        assert_eq!(notches(1.0e6).0, 100);
        assert_eq!(notches(-1.0e6).0, -100);
    }

    #[test]
    fn printable_keys_type_and_the_rest_press() {
        let none = Held::default();
        let shift = Held {
            shift: true,
            ..none
        };
        let cmd = Held { cmd: true, ..none };
        let both = Held {
            control: true,
            shift: true,
            ..none
        };
        assert_eq!(press("a", Some("a"), none), Some(Press::Text("a".into())));
        assert_eq!(press("a", Some("A"), shift), Some(Press::Text("A".into())));
        assert_eq!(
            press("space", Some(" "), none),
            Some(Press::Text(" ".into()))
        );
        assert_eq!(press("q", Some("q"), cmd), Some(Press::Key("cmd+q".into())));
        assert_eq!(
            press("t", Some("T"), both),
            Some(Press::Key("control+shift+t".into()))
        );
        assert_eq!(
            press("enter", Some("\n"), none),
            Some(Press::Key("return".into()))
        );
        assert_eq!(
            press("tab", Some("\t"), shift),
            Some(Press::Key("shift+tab".into()))
        );
        assert_eq!(
            press("escape", None, none),
            Some(Press::Key("escape".into()))
        );
        assert_eq!(press("f5", None, none), Some(Press::Key("f5".into())));
        assert_eq!(press("left", None, none), Some(Press::Key("left".into())));
        assert_eq!(press("", None, none), None);
    }

    #[test]
    fn a_picture_is_as_large_as_its_largest_box_shows_it() {
        let boxed = |fit, size| Drawn { fit, size };
        let small = boxed(MachineFit::Contain, (200., 200.));
        assert_eq!(largest(&[small], SCREEN), (200, 100));
        // Cropped to fill, it is drawn larger than its box.
        let filled = boxed(MachineFit::Cover, (200., 200.));
        assert_eq!(largest(&[small, filled], SCREEN), (400, 200));
        assert_eq!(largest(&[filled, small], SCREEN), (400, 200));
        // Never past the guest's own pixels, nor down to nothing.
        let huge = boxed(MachineFit::Contain, (9000., 9000.));
        assert_eq!(largest(&[small, huge], SCREEN), SCREEN);
        let sliver = boxed(MachineFit::Contain, (0.2, 9.));
        assert_eq!(largest(&[sliver], SCREEN), (1, 1));
        assert_eq!(largest(&[], SCREEN), SCREEN);
    }
}
