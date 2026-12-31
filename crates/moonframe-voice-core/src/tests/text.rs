use crate::{remove_code_fences, remove_tables, speakable, speakable_with};

#[test]
fn markdown_reads_as_words() {
    assert_eq!(
        speakable("## Done\n- **Lint** passed, see [the PR](https://x.y/1)."),
        "Done Lint passed, see the PR."
    );
    assert_eq!(
        speakable("Run this:\n```sh\nrm -rf x\n```\nThen `just ci`."),
        "Run this: Then just ci."
    );
    assert_eq!(speakable("Tests :big[pass].\n::confetti"), "Tests pass.");
    assert_eq!(speakable("Tests :green[**pass**]."), "Tests pass.");
    assert_eq!(
        speakable("Tests pass.\n::next Commit and open a PR"),
        "Tests pass."
    );
    assert_eq!(
        speakable("Ready.\n::button[Install with OTA](https://x.y/ota)"),
        "Ready. Install with OTA"
    );
    assert_eq!(
        speakable("1. First\n2. Second\n> quoted"),
        "First Second quoted"
    );
    assert_eq!(speakable("```\ncode only\n```"), "");
    assert_eq!(speakable("It *is* _really_ fine."), "It is really fine.");
    assert_eq!(
        speakable("Keep snake_case_names and 2*3*4."),
        "Keep snake_case_names and 2*3*4."
    );
    assert_eq!(speakable("~~old~~ new ![logo](a.png)"), "old new logo");
    assert_eq!(speakable("A [bracket] stays"), "A [bracket] stays");
}

#[test]
fn addresses_read_as_the_words_asked_for() {
    assert_eq!(
        speakable("Open https://example.com/a now."),
        "Open a link now."
    );
    assert_eq!(
        speakable_with(
            "See http://a.b and https://c.d/e?f=1",
            "the link in the chat"
        ),
        "See the link in the chat and the link in the chat"
    );
}

#[test]
fn tables_are_left_out_but_other_pipes_stay() {
    assert_eq!(
        speakable("Summary:\n| Name | Status |\n| --- | --- |\n| CI | Pass |\nAll green."),
        "Summary: All green."
    );
    assert_eq!(
        speakable("Name | Status\n:--- | ---:\nCI | Pass\nDone."),
        "Done."
    );
    assert_eq!(
        speakable("Use a | b | c in a shell."),
        "Use a | b | c in a shell."
    );
    assert_eq!(
        speakable("| one row |\n| no separator |"),
        "| one row | | no separator |"
    );
}

#[test]
fn remove_tables_keeps_everything_around_a_table() {
    let text = "Before\n| a | b |\n|---|---|\n| 1 | 2 |\nAfter";
    assert_eq!(remove_tables(text), "Before\nAfter");
    assert_eq!(remove_tables("col +---+--- end"), "col +---+--- end");
    assert_eq!(remove_tables("x\n---+---\na+b"), "x\n---+---\na+b");
    assert_eq!(remove_tables("no table here\n"), "no table here\n");
    assert_eq!(
        remove_tables("a | b | c\nd | e | f"),
        "a | b | c\nd | e | f"
    );
    assert_eq!(remove_tables("+---+---+\n| a | b |\n+---+---+"), "");
}

#[test]
fn remove_code_fences_drops_blocks_and_an_unclosed_one_to_the_end() {
    assert_eq!(remove_code_fences("a\n```rust\nlet x;\n```\nb"), "a\nb");
    assert_eq!(remove_code_fences("a\n  ```\nopen"), "a");
    assert_eq!(remove_code_fences("plain"), "plain");
}
