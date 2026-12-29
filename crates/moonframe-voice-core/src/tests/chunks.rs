use crate::{GATHER, LONGEST, SpeechChunks};

#[test]
fn the_first_sentence_goes_as_soon_as_it_ends() {
    let mut chunks = SpeechChunks::default();
    assert_eq!(chunks.next("Almost. Lint"), ["Almost."]);
    // The sentence may not be over at the end of the text.
    assert!(chunks.next("Almost. Lint passed").is_empty());
    assert_eq!(chunks.finish("Almost. Lint passed"), ["Lint passed"]);
}

#[test]
fn a_button_line_is_never_cut_at_its_labels_sentence_end() {
    let reply = "::button[Yes! Open it](https://x.test)";
    let mut chunks = SpeechChunks::default();
    assert!(chunks.next(reply).is_empty());
    assert_eq!(chunks.finish(reply), ["Yes! Open it"]);
    let reply = "Done. ::not a cut\n::button[Yes! Open it](https://x.test)\nNext. More";
    let mut chunks = SpeechChunks::default();
    let mut pieces = chunks.next(reply);
    pieces.extend(chunks.finish(reply));
    assert_eq!(pieces.concat().matches("Open it").count(), 1, "{pieces:?}");
    assert!(!pieces.concat().contains("]("), "{pieces:?}");
}

#[test]
fn later_pieces_gather_sentences_up_to_a_paragraph() {
    let mut chunks = SpeechChunks::default();
    let first = "Yes. ".to_owned();
    assert_eq!(chunks.next(&first), ["Yes."]);
    let short = first + "One thing. Two things. ";
    assert!(chunks.next(&short).is_empty());
    let paragraph = short + "Three.\n\nNext part";
    assert_eq!(chunks.next(&paragraph), ["One thing. Two things. Three."]);
    let long = paragraph + &" word word word.".repeat(20) + " ";
    let pieces = chunks.next(&long);
    assert_eq!(pieces.len(), 1);
    assert!(pieces[0].starts_with("Next part word"));
    assert!(pieces[0].chars().count() >= GATHER);
}

#[test]
fn numbers_and_versions_are_not_sentence_ends() {
    let mut chunks = SpeechChunks::default();
    assert!(chunks.next("Version 1.2 is out").is_empty());
    assert_eq!(chunks.next("Version 1.2 is out. Then"), [
        "Version 1.2 is out."
    ]);
}

#[test]
fn a_run_on_is_cut_at_a_space() {
    let mut chunks = SpeechChunks::default();
    assert_eq!(chunks.next("Hi. "), ["Hi."]);
    let pieces = chunks.next(&("Hi. ".to_owned() + &"word ".repeat(200)));
    assert!(!pieces.is_empty());
    assert!(
        pieces
            .iter()
            .all(|piece| piece.chars().count() <= LONGEST + 1 && !piece.ends_with("wor"))
    );
}

#[test]
fn replaced_text_starts_from_where_it_stands() {
    let mut chunks = SpeechChunks::default();
    assert_eq!(chunks.next("A long first sentence here. "), [
        "A long first sentence here."
    ]);
    // Shorter text than was taken: nothing is said twice or lost.
    assert!(chunks.next("Short").is_empty());
    assert!(chunks.finish("Short").is_empty());
}

#[test]
fn a_code_block_cut_at_a_blank_line_stays_unread() {
    let mut chunks = SpeechChunks::default();
    let answer = "Here is the fix. Read it in the chat.\n\n```swift\nlet a = 1.\n\nlet b = 2. \n```\n\nIt passes the tests. ";
    let mut pieces = chunks.next(answer);
    pieces.extend(chunks.finish(&(answer.to_owned() + "Done.")));
    let spoken = pieces.join(" ");
    assert!(!spoken.contains("let"));
    assert!(spoken.contains("Read it in the chat."));
    assert!(spoken.contains("It passes the tests."));
    assert!(spoken.ends_with("Done."));
}

#[test]
fn a_table_arriving_in_pieces_is_never_read() {
    let mut chunks = SpeechChunks::default();
    let answer = "Results.\n\n| Check | State |\n|---|---|\n| Lint | Pass |\n\nAll good. ";
    let mut pieces = chunks.next(answer);
    pieces.extend(chunks.finish(answer));
    assert_eq!(pieces, ["Results.", "All good."]);
}

#[test]
fn link_words_are_the_apps_own() {
    let mut chunks = SpeechChunks::default().with_link_words("the link in the chat");
    assert_eq!(chunks.finish("Open https://x.y now."), [
        "Open the link in the chat now."
    ]);
}

#[test]
fn a_sentence_end_inside_a_link_is_not_a_cut() {
    let mut chunks = SpeechChunks::default();
    let answer = "See [Hello. World](https://x.test/a. b) now. Then more";
    assert_eq!(chunks.next(answer), ["See Hello. World now."]);
    assert_eq!(chunks.finish(answer), ["Then more"]);
}

#[test]
fn a_sentence_end_inside_a_table_cell_is_not_a_cut() {
    let answer =
        "Results. | Check | Note |\n|---|---|\n| Lint | Done. Fine. |\n| Tests | Ok. |\nAll good. ";
    let mut chunks = SpeechChunks::default();
    let mut pieces = Vec::new();
    // Arriving a character at a time, as a stream does.
    for end in answer.char_indices().map(|(at, _)| at) {
        pieces.extend(chunks.next(&answer[..end]));
    }
    pieces.extend(chunks.finish(answer));
    let spoken = pieces.join(" ");
    assert!(!spoken.contains('|'), "{pieces:?}");
    assert!(!spoken.contains("Fine"), "{pieces:?}");
    assert!(spoken.ends_with("All good."), "{pieces:?}");
}

#[test]
fn a_line_with_a_pipe_that_is_no_table_is_still_cut_at_its_sentences() {
    let mut chunks = SpeechChunks::default();
    assert_eq!(chunks.next("Use a | b. Next sentence. "), ["Use a | b."]);
    // A row that never ends is cut like any run-on, short enough to speak.
    let mut chunks = SpeechChunks::default();
    let endless = "| ".to_owned() + &"cell ".repeat(2000);
    let mut pieces = chunks.next(&endless);
    pieces.extend(chunks.finish(&endless));
    assert!(
        pieces.iter().all(|piece| piece.len() <= LONGEST + 1),
        "{}",
        pieces.len()
    );
}

#[test]
fn a_table_without_leading_pipes_is_still_left_out() {
    let mut chunks = SpeechChunks::default();
    let answer = "Results.\n\nName | State\n---|---\nLint | Done. Fine.\n\nAll good. ";
    let mut pieces = Vec::new();
    for end in answer.char_indices().map(|(at, _)| at) {
        pieces.extend(chunks.next(&answer[..end]));
    }
    pieces.extend(chunks.finish(answer));
    let spoken = pieces.join(" ");
    assert!(spoken.starts_with("Results."), "{pieces:?}");
    assert!(
        !spoken.contains("Fine") && !spoken.contains('|'),
        "{pieces:?}"
    );
    assert!(spoken.ends_with("All good."), "{pieces:?}");
}

#[test]
fn a_stream_edit_can_put_the_next_words_inside_code() {
    let mut chunks = SpeechChunks::default();
    assert_eq!(chunks.next("Run\n\n"), ["Run"]);
    assert_eq!(chunks.finish("```\n\ncargo check\n```\nIt passed."), [
        "It passed."
    ]);
}

#[test]
#[ignore = "run optimized with --ignored --nocapture"]
fn measure_speech_chunks() {
    let answer = "Done. See [the result](https://example.org). Next paragraph.\n\n".repeat(16);
    let start = std::time::Instant::now();
    for _ in 0..1000 {
        let mut chunks = SpeechChunks::default();
        for end in (32..answer.len()).step_by(32) {
            std::hint::black_box(chunks.next(&answer[..end]));
        }
        std::hint::black_box(chunks.finish(&answer));
    }
    eprintln!("streamed reply: {:?}/answer", start.elapsed() / 1000);
}
