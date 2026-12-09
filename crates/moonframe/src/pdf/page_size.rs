//! `paper = "css"`: the paper a page's own `@page` rule asks for, read from
//! the loaded page (its `size`, and its margins when it gives them) and
//! made into points, as a browser that prefers the CSS page size prints.

#![cfg_attr(
    not(all(feature = "browser", target_os = "macos")),
    allow(dead_code, reason = "PDFs are made on macOS alone, so far")
)]

/// What [`read`] runs in the page, in a world of the app's own (the page's
/// script may be off): the `size` and margins of the `@page` rules (without
/// a selector) that apply when printing, the last one winning (with
/// `!important` beating normal declarations) as the cascade has it, as JSON.
/// It walks into `@media` (when it prints), `@supports` (when supported),
/// `@import` (when its media prints) and other blocks of rules (`@layer`),
/// and passes over disabled sheets and those for other media.
pub(crate) const SCRIPT: &str = r#"(() => {
  const found = { size: "", margin: ["", "", "", ""] };
  const important = { size: false, margin: [false, false, false, false] };
  // Whether a media list applies when printing: none, or a query for
  // print or all media (or features alone), or one that rules out another.
  const printing = (media) => {
    const text = ((media && media.mediaText) || "").trim().toLowerCase();
    if (!text) return true;
    return text.split(",").some((query) => {
      const words = query.trim().replace(/^only\s+/, "");
      if (!words) return false;
      const not = /^not\s+/.test(words);
      const type = words.replace(/^not\s+/, "").split(/[\s(]/)[0];
      const prints = type === "" || type === "print" || type === "all";
      return not ? type !== "print" && type !== "all" : prints;
    });
  };
  const isImportant = (style, name) =>
    Boolean(style.getPropertyPriority && style.getPropertyPriority(name) === "important");
  const read = (rule) => {
    const size = rule.style.getPropertyValue("size");
    const sizeImportant = isImportant(rule.style, "size");
    if (size && (sizeImportant || !important.size)) {
      found.size = size;
      important.size = sizeImportant;
    }
    ["top", "right", "bottom", "left"].forEach((side, at) => {
      const name = "margin-" + side;
      const margin = rule.style.getPropertyValue(name);
      const marginImportant = isImportant(rule.style, name);
      if (margin && (marginImportant || !important.margin[at])) {
        found.margin[at] = margin;
        important.margin[at] = marginImportant;
      }
    });
  };
  const walk = (rules, depth) => {
    if (!rules || depth > 16) return;
    for (const rule of rules) {
      if (rule.type === CSSRule.PAGE_RULE) {
        if (!(rule.selectorText || "").trim()) read(rule);
      } else if (rule.type === CSSRule.MEDIA_RULE) {
        if (printing(rule.media)) walk(rule.cssRules, depth + 1);
      } else if (rule.type === CSSRule.SUPPORTS_RULE) {
        if (typeof CSS !== "undefined" && CSS.supports && CSS.supports(rule.conditionText)) {
          walk(rule.cssRules, depth + 1);
        }
      } else if (rule.type === CSSRule.IMPORT_RULE) {
        if (printing(rule.media)) sheet(rule.styleSheet, depth + 1);
      } else if (rule.cssRules) {
        walk(rule.cssRules, depth + 1);
      }
    }
  };
  const sheet = (style, depth) => {
    if (!style || style.disabled || !printing(style.media)) return;
    let rules;
    try { rules = style.cssRules; } catch (_) { return; }
    walk(rules, depth);
  };
  for (const style of document.styleSheets) sheet(style, 0);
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

    /// `SCRIPT` itself, run by macOS's JavaScript (`osascript`) over
    /// stylesheets as a page has them: what applies when printing is read,
    /// in order with `!important` winning over normal rules, the rest
    /// passed over.
    #[test]
    #[cfg(target_os = "macos")]
    fn the_script_reads_the_page_rules_that_print_and_no_other() {
        let mock = r#"
            var CSSRule = { IMPORT_RULE: 3, MEDIA_RULE: 4, PAGE_RULE: 6, SUPPORTS_RULE: 12 };
            var CSS = { supports: (condition) => condition !== "(display: nope)" };
            var page = (size, margin, priority) => ({ type: 6, selectorText: "", style: {
                getPropertyValue: (name) => name === "size" ? size : (name.startsWith("margin-") ? margin : ""),
                getPropertyPriority: (name) => (priority && priority[name]) || "" } });
            var media = (text, rules) => ({ type: 4, media: { mediaText: text }, cssRules: rules });
            var document = { styleSheets: [
                { media: { mediaText: "" }, cssRules: [
                    page("6in 4in", "0.25in", { size: "important", "margin-top": "important" }),
                    media("print", [
                        page("letter", ""),
                        page("A5", "1in", { size: "important" }),
                        page("legal", ""),
                    ]),
                    { type: 12, conditionText: "(display: nope)", cssRules: [page("ledger", "", { size: "important" })] },
                    { type: 6, selectorText: ":first", style: {
                        getPropertyValue: () => "letter",
                        getPropertyPriority: () => "important" } },
                ] },
                // For the screen only, or switched off: not printed.
                { media: { mediaText: "screen" }, cssRules: [page("letter", "", { size: "important" })] },
                { media: { mediaText: "screen, " }, cssRules: [page("legal", "", { size: "important" })] },
                { disabled: true, media: { mediaText: "" }, cssRules: [page("legal", "", { size: "important" })] },
                { media: { mediaText: "" }, cssRules: [
                    media("not print", [page("a3", "", { size: "important" })]),
                    { type: 3, media: { mediaText: "print" }, styleSheet: { media: { mediaText: "" },
                        cssRules: [{ cssRules: [page("", "0.5in")] }] } },
                ] },
            ] };
        "#;
        let program = format!("{mock}\n{}", super::SCRIPT);
        let Ok(output) = std::process::Command::new("osascript")
            .args(["-l", "JavaScript", "-e", &program])
            .output()
        else {
            return;
        };
        let json = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let found = read(json.trim());
        // Nested `@media print`'s `A5 !important` beats the earlier `6in 4in
        // !important` and resists the later normal `legal`, while ignoring
        // screen sheets (including trailing comma), disabled sheets,
        // unsupported `@supports`, `:first`, and `not print`.
        assert!(close(found.size, 419.53, 595.28), "{json}");
        // Top margin stays 0.25in (`!important`), while the other three sides
        // take 0.5in from the later imported print sheet's `@layer`-like block.
        assert_eq!(
            found.margins,
            [Some(18.0), Some(36.0), Some(36.0), Some(36.0)],
            "{json}"
        );
    }
}
