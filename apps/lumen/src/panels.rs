//! In-memory fixtures and actions. No tools, credentials or workspace access.
use crate::catalog::{Item, Menu, item};

pub const SESSIONS: &[Item] = &[
    item("Empty searches", "moonframe · main", "2m ago").shows(&[
        "Skip empty queries before calling the search provider.",
        "Empty searches now return locally. All eight tests passed.",
    ]),
    item("Cache invalidation", "moonframe · cache", "12m ago").shows(&[
        "Why do stale results survive a workspace switch?",
        "The cache key omits the workspace. I found two callers in src/cache.rs.",
    ]),
    item("Restore tabs", "moonframe · tabs", "Paused").shows(&[
        "Keep the active tab selected after a restart.",
        "Interrupted before the edit. Inspect the saved tab ID before continuing.",
    ]),
    item("Trace startup", "moonframe · perf", "Yesterday").shows(&[
        "Measure the cost of loading the command list.",
        "Most of the delay comes from reading the history file synchronously.",
    ]),
];

pub const FILES: &[Item] = &[
    item("src/search.rs", "Rust", "84 lines").shows(&[
        "fn search(query: &str) -> Vec<Hit> {",
        "    if query.trim().is_empty() { return vec![]; }",
        "    provider.search(query)",
        "}",
    ]),
    item("src/cache.rs", "Rust", "127 lines").shows(&[
        "struct Cache {",
        "    hits: Vec<Hit>,",
        "}",
    ]),
    item("tests/search.rs", "Rust", "65 lines")
        .shows(&["#[test]", "fn empty_query_skips_provider() { … }"]),
    item("Cargo.toml", "Manifest", "33 lines").shows(&[
        "[package]",
        "name = \"search\"",
        "edition = \"2024\"",
    ]),
];

pub const JOBS: &[Item] = &[
    item("Trace search calls", "Explorer", "Running").shows(&[
        "Read src/search.rs and 3 callers.",
        "Following the debounce timer in src/input.rs.",
    ]),
    item("Check regressions", "Reviewer", "Running").shows(&[
        "Compared the current patch with main.",
        "Checking behavior for non-ASCII whitespace.",
    ]),
    item("Focused tests", "Shell", "Done")
        .shows(&["cargo test search", "8 passed   0 failed   0 ignored"]),
];

pub const SERVERS: &[Item] = &[
    item("GitHub", "Remote · 3 tools", "Connected").shows(&[
        "api.githubcopilot.com",
        "search_issues   get_pull_request   list_commits",
    ]),
    item("Project docs", "Local · 2 tools", "Connected")
        .shows(&["stdio · docs-server", "search_docs   read_page"]),
    item("Linear", "Remote", "Offline").shows(&["mcp.linear.app", "search_issues   read_issue"]),
];

pub const RULES: &[Item] = &[
    item("Read files", "Workspace", "Allow"),
    item("Edit files", "Workspace", "Ask"),
    item("Run commands", "Shell", "Ask"),
    item("Network access", "External hosts", "Deny"),
];

pub const COMPACT: &[Item] = &[
    item("Keep history", "No changes", "28%")
        .shows(&["Keep all messages and tool output in the active context."]),
    item("Summarize", "Save 18k tokens", "10%").shows(&[
        "Keep recent messages, file references and decisions.",
        "Replace older tool logs and turns with a summary.",
    ]),
];

pub const CONTEXT: &[Item] = &[
    item("Instructions", "System and project rules", "4k"),
    item("Conversation", "Prompts and replies", "10k"),
    item("Tool output", "File reads and commands", "12k"),
    item("Skills", "Loaded instructions", "2k"),
];
pub const USAGE: &[Item] = &[
    item("Five-hour limit", "Resets in 2h 14m", "32%"),
    item("Weekly limit", "Resets Friday", "61%"),
    item("Work API", "Monthly budget · $50", "$12.40"),
];

#[derive(Default)]
pub struct State {
    pub theme: usize,
    pub session: usize,
    compacted: Vec<usize>,
    stopped: Vec<usize>,
    toggled: Vec<usize>,
    rules: Vec<(usize, &'static str)>,
}

impl State {
    pub fn compact(&self) -> bool {
        self.compacted.contains(&self.session)
    }

    pub fn summarize(&mut self) {
        if !self.compact() {
            self.compacted.push(self.session);
        }
    }

    pub fn context(&self) -> u16 {
        if self.compact() {
            10
        } else {
            28
        }
    }

    pub fn status(&self, menu: Menu, index: usize, item: &Item) -> &'static str {
        match menu {
            Menu::Compact if self.compact() => "10%",
            Menu::Jobs if self.stopped.contains(&index) => "Stopped",
            Menu::Mcp if self.toggled.contains(&index) => {
                if item.detail == "Offline" {
                    "Connected"
                } else {
                    "Offline"
                }
            },
            Menu::Permissions => self
                .rules
                .iter()
                .find(|(i, _)| *i == index)
                .map_or(item.detail, |(_, v)| *v),
            Menu::Context if self.compact() => match item.name {
                "Tool output" => "1k",
                "Conversation" => "3k",
                _ => item.detail,
            },
            _ => item.detail,
        }
    }

    pub fn activate(&mut self, menu: Menu, index: usize, item: &Item) -> bool {
        match menu {
            Menu::Jobs if self.status(menu, index, item) == "Running" => self.stopped.push(index),
            Menu::Mcp => {
                if let Some(pos) = self.toggled.iter().position(|i| *i == index) {
                    self.toggled.remove(pos);
                } else {
                    self.toggled.push(index);
                }
            },
            Menu::Permissions => {
                let next = match self.status(menu, index, item) {
                    "Ask" => "Allow",
                    "Allow" => "Deny",
                    _ => "Ask",
                };
                self.rules.retain(|(i, _)| *i != index);
                self.rules.push((index, next));
            },
            _ => return false,
        }
        true
    }
}
