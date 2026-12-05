//! A field's placeholders (`placeholders = true`): the `[…]` spans in its
//! text, such as a prompt's `[topic]`. A new `value` selects the first, and
//! Tab and shift-Tab select the next and the previous; past the last, Tab
//! moves on as usual.

use std::ops::Range;

/// The `[…]` spans in `text`, brackets included, in bytes: no bracket or
/// line break inside, and something between.
pub(super) fn spans(text: &str) -> Vec<Range<usize>> {
    let mut spans = Vec::new();
    let mut open = None;
    for (at, c) in text.char_indices() {
        match c {
            '[' => open = Some(at),
            ']' => {
                if let Some(start) = open.take()
                    && at > start + 1
                {
                    spans.push(start..at + 1);
                }
            },
            '\n' => open = None,
            _ => {},
        }
    }
    spans
}

/// The first placeholder in `text`.
pub(super) fn first(text: &str) -> Option<Range<usize>> {
    spans(text).into_iter().next()
}

/// The placeholder after (or, not `forward`, before) `selection`, if any.
pub(super) fn step(text: &str, selection: &Range<usize>, forward: bool) -> Option<Range<usize>> {
    let spans = spans(text);
    if forward {
        spans
            .into_iter()
            .find(|span| span.start >= selection.end && *span != *selection)
    } else {
        spans
            .into_iter()
            .rev()
            .find(|span| span.end <= selection.start && *span != *selection)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const PROMPT: &str = "Write about [topic] for [audience] in [tone].";

    fn text(range: Option<Range<usize>>) -> Option<&'static str> {
        range.map(|range| &PROMPT[range])
    }

    #[test]
    fn placeholders_are_bracketed_spans() {
        let found: Vec<&str> = spans(PROMPT)
            .into_iter()
            .map(|span| &PROMPT[span])
            .collect();
        assert_eq!(found, ["[topic]", "[audience]", "[tone]"]);
        // Empty, nested or broken by a line, they are none: the innermost
        // pair is.
        let odd = "[] [a [b] c] [d\ne]";
        let found: Vec<&str> = spans(odd).into_iter().map(|span| &odd[span]).collect();
        assert_eq!(found, ["[b]"]);
        assert_eq!(text(first(PROMPT)), Some("[topic]"));
        assert_eq!(first("no placeholders"), None);
        // Bytes, whatever the characters.
        let wide = "Zoë: [nom] ✓";
        assert_eq!(first(wide).map(|span| &wide[span]), Some("[nom]"));
    }

    #[test]
    fn tab_walks_the_placeholders_and_stops_at_the_ends() {
        let topic = first(PROMPT).unwrap();
        let audience = step(PROMPT, &topic, true).unwrap();
        assert_eq!(&PROMPT[audience.clone()], "[audience]");
        let tone = step(PROMPT, &audience, true).unwrap();
        assert_eq!(&PROMPT[tone.clone()], "[tone]");
        // Past the last, Tab moves on as usual.
        assert_eq!(step(PROMPT, &tone, true), None);
        assert_eq!(text(step(PROMPT, &tone, false)), Some("[audience]"));
        assert_eq!(step(PROMPT, &topic, false), None);
        // From a caret in the text: the next one after it.
        assert_eq!(text(step(PROMPT, &(0..0), true)), Some("[topic]"));
        let in_audience = audience.start + 2;
        assert_eq!(
            text(step(PROMPT, &(in_audience..in_audience), true)),
            Some("[tone]")
        );
    }
}
