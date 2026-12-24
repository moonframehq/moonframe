//! What is kept as an agent tells a chat again, and how texts are cut.

use {
    crate::history::{
        day, pages,
        said::{Merge, Said, merge, missing},
        words,
    },
    chrono::{FixedOffset, TimeZone as _},
};

/// `>` begins what the user said.
fn told(lines: &[&str]) -> Vec<Said> {
    lines
        .iter()
        .map(|line| match line.strip_prefix('>') {
            Some(text) => Said::user(text.to_owned()),
            None => Said::agent((*line).to_owned()),
        })
        .collect()
}

#[test]
fn words_are_kept_once_and_never_lost() {
    let after = |kept: &[&str], new: &[&str]| -> Vec<String> {
        let (kept, new) = (told(kept), told(new));
        let Merge { keep, add } = merge(&kept, &new);
        let all = kept[..keep].iter().chain(&add);
        all.map(|said| {
            format!(
                "{}{}",
                if said.user {
                    ">"
                } else {
                    ""
                },
                said.text
            )
        })
        .collect()
    };
    for (kept, new, whole) in [
        (&[][..], &[">a", "1"][..], &[">a", "1"][..]),
        (&[">a", "1"], &[], &[">a", "1"]),
        (&[">a", "1"], &[">a", "1"], &[">a", "1"]),
        (&[">a", "1"], &[">a", "1", ">b", "2"], &[
            ">a", "1", ">b", "2",
        ]),
        // The turn went on since.
        (&[">a", "1"], &[">a", "1", "2"], &[">a", "1", "2"]),
        (&[">a", "hal"], &[">a", "half"], &[">a", "half"]),
        // The program dropped the start.
        (&[">a", "1", ">b", "2"], &[">b", "2", ">c", "3"], &[
            ">a", "1", ">b", "2", ">c", "3",
        ]),
        (&[">a", "1", ">b", "2"], &["1", ">b", "2", ">c", "3"], &[
            ">a", "1", ">b", "2", ">c", "3",
        ]),
        (&[">a", "1", "2"], &["2", "3"], &[">a", "1", "2", "3"]),
        // The same prompt many times, the first of them dropped.
        (&[">go", "1", ">go", "2"], &[">go", "2", ">go", "3"], &[
            ">go", "1", ">go", "2", ">go", "3",
        ]),
        // An agent's own record cuts its answers otherwise.
        (&[">a", "one", "two"], &[">a", "one\n\ntwo", ">b", "3"], &[
            ">a", "one", "two", ">b", "3",
        ]),
        // It tells less than was heard.
        (&[">a", "1", ">b", "2"], &[">a", "1"], &[
            ">a", "1", ">b", "2",
        ]),
        // It began anew: with another prompt, and with the same.
        (&[">a", "1"], &[">b", "2"], &[">a", "1", ">b", "2"]),
        (&[">a", "1"], &[">a", "other"], &[">a", "1", ">a", "other"]),
        (&[">👍", "1"], &[">?", "2"], &[">👍", "1", ">?", "2"]),
    ] {
        assert_eq!(after(kept, new), whole, "{kept:?} then {new:?}");
    }
}

#[test]
fn words_are_compared_without_accents_or_case() {
    let cut = |text: &str| {
        let mut out = String::new();
        words::plain(text, &mut out);
        out
    };
    assert_eq!(
        cut("Un CAFÉ, l'été—Zu\u{308}rich 42!"),
        "un cafe l ete zurich 42 "
    );
    assert_eq!(cut("東京へ go"), "東 京 へ go ");
    assert_eq!(cut("  …!? "), "");
    let mut places = Vec::new();
    words::each("l'E\u{301}te\u{301} ici", |word, plain| {
        places.push((word.start, word.end, plain.to_owned()));
        true
    });
    assert_eq!(places[1], (2, 9, "ete".to_owned()));
    assert_eq!(pages::terms("\"a\" OR b* NEAR(c)"), [
        "a", "or", "b", "near", "c"
    ]);
}

#[test]
fn a_time_reads_as_a_list_says_it() {
    let zone = FixedOffset::east_opt(2 * 3600).unwrap();
    let at = |year, month, day, hour| {
        let at = zone
            .with_ymd_and_hms(year, month, day, hour, 20, 0)
            .unwrap();
        u64::try_from(at.timestamp_millis()).unwrap()
    };
    let now = at(2026, 12, 1, 1);
    for (then, heading, time) in [
        (now, "Today", "01:20"),
        (at(2026, 11, 30, 23), "Yesterday", "23:20"),
        (at(2026, 11, 28, 9), "November", "Nov 28"),
        (at(2025, 1, 3, 9), "2025", "Jan 2025"),
        // From a clock that ran ahead.
        (at(2027, 1, 3, 9), "2027", "Jan 2027"),
    ] {
        assert_eq!(
            day::label(then, now, &zone),
            (heading.to_owned(), time.to_owned())
        );
    }
    assert_ne!(day::of(now, &zone), day::of(now - 2 * 3_600_000, &zone));
}

#[test]
fn what_is_left_out_is_found() {
    let kept = told(&["> A", "a", "> B", "b", "b2", "> C", "c"]);
    let left = |lines: &[&str]| {
        let missing = missing(&kept, &told(lines));
        (missing.keep, missing.known)
    };
    // All of it, and more.
    assert_eq!(
        left(&["> A", "a", "> B", "b", "b2", "> C", "c", "> D"]),
        (0, false)
    );
    // Its end, from a prompt or the middle of a turn.
    assert_eq!(left(&["> C", "c"]), (5, false));
    assert_eq!(left(&["b2", "> C", "c", "> D", "d"]), (4, false));
    // Its start alone.
    assert_eq!(left(&["> A", "a"]), (7, true));
    // Only what is new.
    assert_eq!(left(&["> D", "d"]), (7, false));
}
