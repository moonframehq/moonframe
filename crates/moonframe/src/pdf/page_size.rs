//! `paper = "css"`: the paper a page's own `@page` rule asks for, read from
//! the loaded page (its `size`, and its margins when it gives them) and
//! made into points, as a browser that prefers the CSS page size prints.

#![cfg_attr(
    not(all(feature = "browser", target_os = "macos")),
    allow(dead_code, reason = "PDFs are made on macOS alone, so far")
)]

/// What [`read`] runs in the page, in a world of the app's own (the page's
/// script may be off): the last `@page` rule without a selector's `size`
/// and margins, as JSON.
pub(crate) const SCRIPT: &str = r#"(() => {
  const found = { size: "", margin: ["", "", "", ""] };
  for (const sheet of document.styleSheets) {
    let rules;
    try { rules = sheet.cssRules; } catch (_) { continue; }
    for (const rule of rules) {
      if (rule.type !== CSSRule.PAGE_RULE || rule.selectorText) continue;
      const size = rule.style.getPropertyValue("size");
      if (size) found.size = size;
      ["top", "right", "bottom", "left"].forEach((side, at) => {
        const margin = rule.style.getPropertyValue("margin-" + side);
        if (margin) found.margin[at] = margin;
      });
    }
  }
  return JSON.stringify(found);
})()"#;

/// The smallest and largest side a page may have, in points: a stamp to
/// about five metres, so a typo prints, small or large, rather than not.
const SIDES: std::ops::RangeInclusive<f64> = 36.0..=14_400.0;
/// The largest margin, in points: two inches.
const MOST_MARGIN: f64 = 144.0;

/// A page's `@page` rule, in points.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct CssPage {
    /// Width and height, when it names a size.
    pub(crate) size: Option<(f64, f64)>,
    /// `landscape` or `portrait`, when it says one: alone, it turns the
    /// system's paper.
    pub(crate) landscape: Option<bool>,
    /// Top, right, bottom and left, each when it gives one.
    pub(crate) margins: [Option<f64>; 4],
}

impl CssPage {
    /// The paper to print on, `fallback` (the system's) where the page
    /// names no size.
    pub(crate) fn paper(&self, fallback: (f64, f64)) -> (f64, f64) {
        let (width, height) = self.size.unwrap_or(fallback);
        match self.landscape {
            Some(true) => (width.max(height), width.min(height)),
            Some(false) => (width.min(height), width.max(height)),
            None => (width, height),
        }
    }
}

/// What [`SCRIPT`] answered, as a page; nothing it can't read.
pub(crate) fn read(json: &str) -> CssPage {
    #[derive(serde::Deserialize)]
    struct Found {
        size: String,
        margin: [String; 4],
    }
    let Ok(found) = serde_json::from_str::<Found>(json) else {
        return CssPage::default();
    };
    let (size, landscape) = size(&found.size);
    CssPage {
        size,
        landscape,
        margins: found
            .margin
            .map(|margin| length(&margin).filter(|points| (0.0..=MOST_MARGIN).contains(points))),
    }
}

/// `size`'s value: a named size or one or two lengths, and an orientation,
/// in either order (`A5 landscape`, `6in 4in`, `landscape`).
fn size(value: &str) -> (Option<(f64, f64)>, Option<bool>) {
    let mut landscape = None;
    let mut lengths = Vec::new();
    let mut named = None;
    for word in value.split_whitespace().map(str::to_ascii_lowercase) {
        match word.as_str() {
            "landscape" => landscape = Some(true),
            "portrait" => landscape = Some(false),
            "auto" => {},
            other => match NAMED.iter().find(|(name, _)| *name == other) {
                Some((_, size)) => named = Some(*size),
                None => match length(other) {
                    Some(points) => lengths.push(points),
                    None => return (None, None),
                },
            },
        }
    }
    let size = match (named, lengths.as_slice()) {
        (Some(size), []) => Some(size),
        (None, [side]) => Some((*side, *side)),
        (None, [width, height]) => Some((*width, *height)),
        _ => None,
    };
    let size = size.filter(|(width, height)| SIDES.contains(width) && SIDES.contains(height));
    (size, landscape)
}

/// The page sizes CSS names, portrait, in points.
const NAMED: &[(&str, (f64, f64))] = &[
    // keep-sorted start
    ("a3", (841.89, 1190.55)),
    ("a4", (595.28, 841.89)),
    ("a5", (419.53, 595.28)),
    ("b4", (708.66, 1000.63)),
    ("b5", (498.9, 708.66)),
    ("jis-b4", (728.5, 1031.81)),
    ("jis-b5", (515.91, 728.5)),
    ("ledger", (792.0, 1224.0)),
    ("legal", (612.0, 1008.0)),
    ("letter", (612.0, 792.0)),
    // keep-sorted end
];

/// A CSS length as points: `6in`, `10cm`, `20mm`, `12pt`, `96px`, `3pc`,
/// `40q`; `0` alone too. Anything else (a percentage, `auto`) is none.
fn length(value: &str) -> Option<f64> {
    let value = value.trim().to_ascii_lowercase();
    if value == "0" {
        return Some(0.0);
    }
    let unit_at = value.find(|c: char| c.is_ascii_alphabetic())?;
    let (number, unit) = value.split_at(unit_at);
    let number: f64 = number
        .parse()
        .ok()
        .filter(|number: &f64| number.is_finite())?;
    let per = match unit {
        "in" => 72.0,
        "cm" => 72.0 / 2.54,
        "mm" => 72.0 / 25.4,
        "q" => 72.0 / 101.6,
        "pt" => 1.0,
        "pc" => 12.0,
        "px" => 0.75,
        _ => return None,
    };
    Some(number * per)
}

#[cfg(test)]
mod tests {
    use super::{CssPage, read};

    fn page(size: &str, margin: [&str; 4]) -> CssPage {
        let json = serde_json::json!({ "size": size, "margin": margin }).to_string();
        read(&json)
    }

    fn close(found: Option<(f64, f64)>, width: f64, height: f64) -> bool {
        found.is_some_and(|(w, h)| (w - width).abs() < 0.01 && (h - height).abs() < 0.01)
    }

    #[test]
    fn a_page_names_its_size_in_lengths_or_by_name() {
        assert!(close(page("6in 4in", [""; 4]).size, 432.0, 288.0));
        assert!(close(page("10cm", [""; 4]).size, 283.46, 283.46));
        assert!(close(page("A5", [""; 4]).size, 419.53, 595.28));
        assert!(close(page("letter", [""; 4]).size, 612.0, 792.0));
        // Turned, whichever way round it is written.
        let turned = page("landscape A4", [""; 4]);
        assert!(close(Some(turned.paper((0.0, 0.0))), 841.89, 595.28));
        // An orientation alone turns the system's paper.
        let alone = page("landscape", [""; 4]);
        assert_eq!(alone.size, None);
        assert_eq!(alone.paper((612.0, 792.0)), (792.0, 612.0));
    }

    #[test]
    fn what_a_page_cannot_be_is_none() {
        for size in [
            "",
            "auto",
            "6in 4in 2in",
            "50%",
            "huge",
            "1in 1000in",
            "0.1in",
        ] {
            assert_eq!(page(size, [""; 4]).size, None, "{size}");
        }
        assert_eq!(read("not json"), CssPage::default());
    }

    #[test]
    fn margins_are_taken_side_by_side() {
        let found = page("6in 4in", ["0.25in", "", "1cm", "5%"]);
        assert_eq!(found.margins[0], Some(18.0));
        assert_eq!(found.margins[1], None);
        assert!(found.margins[2].is_some_and(|margin| (margin - 28.35).abs() < 0.01));
        assert_eq!(found.margins[3], None);
        // Past two inches is taken for a mistake.
        assert_eq!(page("", ["3in", "", "", ""]).margins[0], None);
    }
}
