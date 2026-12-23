//! A node's label in its box: wrapped at words, a little smaller when that
//! is what it takes, and cut only when even that is too long. The view and
//! the exports share it, so both break a label at the same words.

use {
    crate::{NodeKind, Rect},
    std::{collections::HashMap, rc::Rc},
};

/// A line's height, by its text's size.
pub(crate) const LINE: f32 = 1.3;
/// The sizes tried, by the one asked for, largest first.
const SIZES: [f32; 3] = [1.0, 0.92, 0.84];

pub(crate) struct Fitted {
    pub size: f32,
    pub lines: Vec<String>,
}

/// Labels as last fitted, by node, so a frame that changes neither a label
/// nor its room (a drag, a hover, a pan) measures nothing again.
#[derive(Default)]
pub(crate) struct Kept {
    font: String,
    labels: HashMap<String, KeptLabel>,
}

struct KeptLabel {
    words: String,
    /// The size asked for, and the width and height given.
    room: [f32; 3],
    fitted: Rc<Fitted>,
}

impl Kept {
    /// Starts a frame of `nodes` nodes in `font`: another font measures
    /// everything again, and nodes long gone are let go.
    pub fn frame(&mut self, font: &str, nodes: usize) {
        if self.font != font {
            font.clone_into(&mut self.font);
            self.labels.clear();
        } else if self.labels.len() > nodes {
            self.labels.clear();
        }
    }

    /// Node `id`'s label in `room` (size, width, height), from `fit` when
    /// it isn't the one kept.
    pub fn get(
        &mut self,
        id: &str,
        words: &str,
        room: [f32; 3],
        fit: impl FnOnce() -> Fitted,
    ) -> Rc<Fitted> {
        if let Some(kept) = self.labels.get(id)
            && kept.room == room
            && kept.words == words
        {
            return kept.fitted.clone();
        }
        let fitted = Rc::new(fit());
        self.labels.insert(id.to_owned(), KeptLabel {
            words: words.to_owned(),
            room,
            fitted: fitted.clone(),
        });
        fitted
    }
}

/// The longest start of `text` that fits `width`, ending in an ellipsis.
pub(crate) fn cut(text: &str, width: f32, measure: &mut dyn FnMut(&str) -> f32) -> String {
    let chars: Vec<char> = text.chars().collect();
    let start = |n: usize| chars[..n].iter().collect::<String>() + "…";
    let (mut lo, mut hi) = (0, chars.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if measure(&start(mid)) <= width {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    start(lo)
}

/// The width and height a node of `kind` leaves its label in `r`, at `zoom`.
pub(crate) fn room(kind: NodeKind, r: &Rect, zoom: f32) -> (f32, f32) {
    match kind {
        NodeKind::Diamond => (r.w * 0.6, r.h * 0.55),
        NodeKind::Circle => (r.w * 0.8, r.h - 20.0 * zoom),
        // No outline to keep clear of: sized to its label alone.
        NodeKind::Text => (r.w, r.h),
        // Its folded corner, and text that hangs from the top.
        NodeKind::Note => (r.w - 12.0 * zoom, r.h - 20.0 * zoom),
        _ => (r.w - 12.0 * zoom, r.h - 8.0 * zoom),
    }
}

/// `words` in `width` by `height`, at `size` or a little under. `measure`
/// tells how wide a line is at a size.
pub(crate) fn fit(
    words: &str,
    size: f32,
    width: f32,
    height: f32,
    measure: &mut dyn FnMut(&str, f32) -> f32,
) -> Fitted {
    if measure(words, size) <= width {
        return Fitted {
            size,
            lines: vec![words.to_owned()],
        };
    }
    let mut smallest = None;
    for scale in SIZES {
        let size = size * scale;
        let lines = wrap(words, size, width, measure);
        let fits = lines.len() as f32 * size * LINE <= height
            && lines.iter().all(|line| measure(line, size) <= width);
        if fits {
            return Fitted { size, lines };
        }
        smallest = Some(Fitted { size, lines });
    }
    let mut fitted = smallest.unwrap_or(Fitted {
        size,
        lines: vec![words.to_owned()],
    });
    let most = ((height / (fitted.size * LINE)).floor() as usize).max(1);
    if fitted.lines.len() > most {
        // The last line takes the rest, for the drawing to cut at its end.
        let rest = fitted.lines.split_off(most - 1).join(" ");
        fitted.lines.push(rest);
    }
    fitted
}

fn wrap(
    words: &str,
    size: f32,
    width: f32,
    measure: &mut dyn FnMut(&str, f32) -> f32,
) -> Vec<String> {
    let mut lines = Vec::new();
    let mut current = String::new();
    for word in words.split_whitespace() {
        if current.is_empty() {
            current = word.to_owned();
            continue;
        }
        let tried = format!("{current} {word}");
        if measure(&tried, size) <= width {
            current = tried;
        } else {
            lines.push(std::mem::replace(&mut current, word.to_owned()));
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every letter half as wide as it is tall.
    fn measure(text: &str, size: f32) -> f32 {
        text.chars().count() as f32 * size * 0.5
    }

    fn fitted(words: &str, w: f32, h: f32) -> Fitted {
        let (w, h) = room(NodeKind::Box, &Rect::new(0.0, 0.0, w, h), 1.0);
        fit(words, 14.0, w, h, &mut measure)
    }

    #[test]
    fn two_lines_fit_a_box_of_the_usual_height() {
        let label = fitted("Agent (Claude by default)", 130.0, 52.0);
        assert_eq!(label.lines, ["Agent (Claude by", "default)"]);
        assert_eq!(label.size, 14.0);
    }

    #[test]
    fn three_lines_shrink_rather_than_being_cut() {
        let label = fitted("Status line, left and right ends of it", 120.0, 56.0);
        assert!(label.size < 14.0);
        assert_eq!(
            label.lines.join(" "),
            "Status line, left and right ends of it"
        );
        assert!(label.lines.len() as f32 * label.size * LINE <= 48.0);
    }

    #[test]
    fn a_label_is_fitted_again_only_when_it_or_its_room_changes() {
        let mut kept = Kept::default();
        let mut fits = 0;
        let mut show = |font: &str, words: &str, width: f32| {
            kept.frame(font, 1);
            let label = kept.get("a", words, [14.0, width, 40.0], || {
                fits += 1;
                fit(words, 14.0, width, 40.0, &mut measure)
            });
            (label.lines.join("|"), fits)
        };
        assert_eq!(show("Inter", "one two", 200.0), ("one two".into(), 1));
        assert_eq!(show("Inter", "one two", 200.0), ("one two".into(), 1));
        assert_eq!(show("Inter", "one two", 30.0), ("one|two".into(), 2));
        assert_eq!(show("Inter", "one six", 30.0), ("one|six".into(), 3));
        assert_eq!(show("Menlo", "one six", 30.0), ("one|six".into(), 4));
    }

    #[test]
    fn a_cut_line_is_the_longest_that_fits() {
        let mut wide = |text: &str| measure(text, 10.0);
        assert_eq!(cut("abcdefgh", 25.0, &mut wide), "abcd…");
        assert_eq!(cut("abcdefgh", 1.0, &mut wide), "…");
    }

    #[test]
    fn what_is_still_too_long_ends_in_one_line_to_cut() {
        let label = fitted(&"word ".repeat(40), 120.0, 40.0);
        assert_eq!(label.lines.len(), 2);
        assert!(measure(&label.lines[1], label.size) > 108.0);
    }
}
