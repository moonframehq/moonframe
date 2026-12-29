use {super::*, core::prelude::v1::test};

/// Fits while at most `chars` characters, as a card that width would.
fn within(chars: usize) -> impl FnMut(&str) -> bool {
    move |text: &str| text.chars().count() <= chars
}

#[test]
fn text_that_fits_is_left_whole() {
    assert_eq!(clamp_words("Merged main.", within(40)), "Merged main.");
}

#[test]
fn a_long_summary_is_cut_between_words_with_an_ellipsis() {
    let text = "I'll start by checking which GitHub APIs exist for the remaining steps";
    let cut = clamp_words(text, within(30));
    assert_eq!(cut, "I'll start by checking which\u{2026}");
    assert!(cut.chars().count() <= 30);
    // The longest start that fits, not merely one that does: a character
    // less and the last word goes.
    assert_eq!(clamp_words(text, within(29)), cut);
    assert_eq!(
        clamp_words(text, within(28)),
        "I'll start by checking\u{2026}"
    );
}

#[test]
fn spaces_before_the_cut_are_dropped() {
    assert_eq!(clamp_words("one   two three", within(6)), "one\u{2026}");
}

#[test]
fn a_first_word_too_long_is_cut_inside() {
    assert_eq!(
        clamp_words("Supercalifragilistic word", within(5)),
        "Supe\u{2026}"
    );
    // Not even one character.
    assert_eq!(clamp_words("Super word", within(1)), "\u{2026}");
    // Nothing to cut: an empty summary stays empty.
    assert_eq!(clamp_words("", within(0)), "");
}

#[test]
fn text_without_spaces_is_cut_between_characters() {
    let chinese = "请检查时间线上的卡片为什么没有显示我输入的完整内容".repeat(3);
    let cut = clamp_words(&chinese, within(20));
    assert_eq!(cut.chars().count(), 20);
    assert!(chinese.starts_with(cut.trim_end_matches('\u{2026}')));
    // A few spaces before it do not cost the rest.
    let cut = clamp_words(&format!("PR 887 {chinese}"), within(20));
    assert_eq!(cut.chars().count(), 20);
    let path = "Read /home/me/.config/app/prompts/a-very-long-file-name.md now";
    assert_eq!(clamp_words(path, within(20)), "Read /home/me/.conf\u{2026}");
}

#[test]
fn truncation_preserves_combined_characters() {
    for cluster in ["e\u{301}", "🇫🇷", "👩🏽‍💻"] {
        let text = format!("A{cluster}rest");
        assert_eq!(clamp_words(&text, within(3)), "A…");
        assert_eq!(
            clamp_words(&text, within(cluster.chars().count() + 2)),
            format!("A{cluster}…")
        );
    }
}

#[test]
fn checks_stay_few_for_a_long_summary() {
    let text = "word ".repeat(500);
    let mut checks = 0;
    let _ = clamp_words(&text, |candidate| {
        checks += 1;
        candidate.len() <= 100
    });
    assert!(checks <= 12, "{checks} checks");
}

#[test]
fn a_card_shows_only_the_lines_its_timeline_has_room_for() {
    assert_eq!(card_layout(420.0, false, 3), Some((34.0, 3)));
    // Eight lines take 34 + 8 * 17 points, and 4 stay free above and below.
    assert_eq!(card_layout(178.0, false, 8), Some((34.0, 8)));
    assert_eq!(card_layout(177.0, false, 8), Some((34.0, 7)));
    assert_eq!(card_layout(178.0, true, 8), Some((51.0, 7)));
    assert_eq!(card_layout(220.0, false, 12), Some((34.0, 10)));
}

#[test]
fn a_short_card_needs_room_for_its_header_and_can_omit_the_body() {
    for (day, header) in [(false, 34.0), (true, 51.0)] {
        assert_eq!(card_layout(header - 1.0, day, 3), None);
        assert_eq!(card_layout(header, day, 3), Some((header, 0)));
        assert_eq!(card_layout(header + 24.0, day, 3), Some((header, 0)));
        assert_eq!(card_layout(header + 25.0, day, 3), Some((header, 1)));
    }
}
