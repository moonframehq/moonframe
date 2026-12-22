//! How far a code editor indents: as each language's own formatter does.

use gpui_kit::base::input::TabSize;

/// What Tab and a new line insert in `language`, and how wide a tab shows.
pub(super) fn of(language: &str) -> TabSize {
    let (tab_size, hard_tabs) = match language {
        "go" => (4, true),
        "c" | "cpp" | "java" | "python" | "rust" | "sql" | "swift" => (4, false),
        _ => (2, false),
    };
    TabSize {
        tab_size,
        hard_tabs,
    }
}
