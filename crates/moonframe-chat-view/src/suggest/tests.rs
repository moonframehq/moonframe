use {
    super::*,
    crate::{Limits, Row, prepare},
    herdr_chat_protocol::{Entry, EntryId},
};

fn chat(kinds: Vec<EntryKind>) -> Transcript {
    let mut transcript = Transcript::new("Claude");
    transcript.status = Status::Idle;
    transcript.entries = kinds
        .into_iter()
        .zip(1..)
        .map(|(kind, id)| Entry {
            id: EntryId(id),
            kind,
        })
        .collect();
    transcript
}

fn agent(text: &str) -> EntryKind {
    EntryKind::Agent {
        text: text.to_owned(),
    }
}

fn user(text: &str) -> EntryKind {
    EntryKind::User {
        text: text.to_owned(),
        files: 0,
        note: None,
        guest: None,
    }
}

#[test]
fn an_answer_offers_three_at_most_and_never_shows_the_lines() {
    let long = "x".repeat(MAX_CHARS + 1);
    let text = format!(
        "Done.\n\n::next Add stops\n::next {long}\n  ::next Add stops\n::next\n::next Two\n::next Three\n::next Four\n"
    );
    let transcript = chat(vec![user("Go"), agent(&text)]);
    let view = prepare(&transcript, &Limits::FULL);
    assert_eq!(
        view.suggestions,
        Some(Suggestions {
            entry: "e2".to_owned(),
            steps: vec!["Add stops".to_owned(), "Two".to_owned(), "Three".to_owned()],
        })
    );
    assert!(matches!(&view.rows[1], Row::Answer { text, .. } if text == "Done."));
    assert_eq!(view.last.as_deref(), Some("Done."));
}

#[test]
fn code_and_words_like_the_mark_stay() {
    for text in [
        "```text\n::next Not this\n```\nDone",
        "~~~~\n~~~\n::next Not this\n~~~~",
        "    ::next Indented code",
        "::nextly",
        "Write `::next Do it` at the end",
    ] {
        assert_eq!(without(text, false), text);
        assert!(steps(text).is_empty(), "{text}");
    }
    assert_eq!(steps("```\ncode\n```\n::next Run it"), ["Run it"]);
    assert_eq!(steps("```a``` b\n::next Run it"), ["Run it"]);
}

#[test]
fn a_line_being_written_does_not_flash() {
    for text in [
        "Done.\n:",
        "Done.\n::ne",
        "Done.\n::next",
        "Done.\n::next Add",
    ] {
        assert_eq!(without(text, true), "Done.", "{text}");
    }
    assert_eq!(without("Done.\n::ne", false), "Done.\n::ne");
    assert_eq!(without("```\n::ne", true), "```\n::ne");
}

#[test]
fn nothing_is_offered_while_it_works_or_after_a_new_prompt() {
    let answered = vec![user("Go"), agent("Done.\n::next More")];
    let mut working = chat(answered.clone());
    working.status = Status::Working;
    assert_eq!(suggestions(&working), None);
    let mut kinds = answered;
    kinds.push(user("Something else"));
    assert_eq!(suggestions(&chat(kinds)), None);
}

#[test]
fn an_answer_of_suggestions_alone_draws_no_row() {
    let view = prepare(&chat(vec![user("Go"), agent("::next More")]), &Limits::FULL);
    assert_eq!(view.rows.len(), 1);
    assert!(view.suggestions.is_some());
}
