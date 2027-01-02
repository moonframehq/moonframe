//! Fixture data only. A model choice includes its account and billing route.
use crate::panels;

macro_rules! menus {
    ($($name:ident => ($title:literal, $items:expr),)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Menu { $($name,)* }

        impl Menu {
            pub fn title(self) -> &'static str {
                match self { $(Self::$name => $title,)* }
            }

            pub fn entries(self) -> &'static [Item] {
                match self { $(Self::$name => $items,)* }
            }
        }
    };
}

menus! {
    // keep-sorted start
    Api => ("API key or token", API),
    Approval => ("Allow shell command?", APPROVAL),
    Commands => ("Commands", COMMANDS),
    Compact => ("Compact history", panels::COMPACT),
    Context => ("Context window", panels::CONTEXT),
    Files => ("Attach a file", panels::FILES),
    Jobs => ("Background jobs", panels::JOBS),
    Login => ("Connect a provider", LOGIN),
    Mcp => ("MCP servers", panels::SERVERS),
    Model => ("Choose a model", MODELS),
    Permissions => ("Permissions", panels::RULES),
    Resume => ("Resume session", panels::SESSIONS),
    Skills => ("Add a skill", SKILLS),
    Theme => ("Appearance", THEMES),
    Usage => ("Usage and limits", panels::USAGE),
    // keep-sorted end
}

pub struct Item {
    pub name: &'static str,
    pub source: &'static str,
    pub detail: &'static str,
    pub next: Option<Menu>,
    pub preview: &'static [&'static str],
}

pub(super) const fn item(name: &'static str, source: &'static str, detail: &'static str) -> Item {
    Item {
        name,
        source,
        detail,
        next: None,
        preview: &[],
    }
}

impl Item {
    const fn opens(mut self, menu: Menu) -> Self {
        self.next = Some(menu);
        self
    }

    pub(super) const fn shows(mut self, preview: &'static [&'static str]) -> Self {
        self.preview = preview;
        self
    }
}

pub const COMMANDS: &[Item] = &[
    item("/model", "Switch model and account", "Ctrl K").opens(Menu::Model),
    item("/login", "Connect a provider", "Ctrl L").opens(Menu::Login),
    item("/skills", "Add a skill to this prompt", "Ctrl S").opens(Menu::Skills),
    item("/resume", "Open a saved session", "Ctrl R").opens(Menu::Resume),
    item("/context", "Inspect the context window", "").opens(Menu::Context),
    item("/usage", "Plan limits and API spending", "").opens(Menu::Usage),
    item("/jobs", "Inspect and stop background work", "").opens(Menu::Jobs),
    item("/mcp", "Manage tool servers", "").opens(Menu::Mcp),
    item("/permissions", "Review workspace rules", "").opens(Menu::Permissions),
    item("/compact", "Preview a shorter history", "").opens(Menu::Compact),
    item("/theme", "Preview layouts and colors", "F2").opens(Menu::Theme),
    item("/files", "Attach a workspace file", "@").opens(Menu::Files),
    item("/approval", "Preview a tool request", "Demo").opens(Menu::Approval),
];

pub const MODELS: &[Item] = &[
    item("GPT-5.4", "OpenAI · Personal", "Membership"),
    item("GPT-5.4", "OpenAI · Work", "API key"),
    item("Claude Sonnet 4.6", "Anthropic · Work", "API key"),
    item("Claude Opus 4.6", "GitHub Copilot", "Membership"),
    item("Qwen3 Coder", "Ollama · localhost", "Local"),
];

const LOGIN: &[Item] = &[
    item("OpenAI Codex", "Membership", "Browser").shows(&[
        "Sign in with your existing plan",
        "Continue in your browser, then return to this terminal.",
        "Over SSH, use a sign-in link and a one-time callback.",
    ]),
    item("GitHub Copilot", "Membership", "Device code").shows(DEVICE),
    item("Kimi", "Membership", "Device code").shows(DEVICE),
    item("API key or token", "Hosted provider", "Choose provider")
        .opens(Menu::Api)
        .shows(&[
            "Pay by usage",
            "Choose a provider and reference an environment variable.",
            "Only the reference appears in your profile.",
        ]),
    item("Local server", "OpenAI compatible", "Endpoint").shows(&[
        "Use a local endpoint",
        "http://localhost:11434/v1",
        "Cloud fallback is off. Pick a model after discovery.",
    ]),
];

const DEVICE: &[&str] = &[
    "Sign in on another device",
    "Open the provider’s verification page and enter the short code.",
    "Device code    DEMO-ONLY",
];

const API: &[Item] = &[
    item("OpenAI", "OPENAI_API_KEY", "Metered"),
    item("Anthropic", "ANTHROPIC_API_KEY", "Metered"),
    item("OpenRouter", "OPENROUTER_API_KEY", "Metered"),
    item("Custom endpoint", "Choose variable", "Custom"),
];

const SKILLS: &[Item] = &[
    item("review", "Find bugs in the working diff", "Project").shows(&[
        "Read the diff and nearby callers. Rank issues by impact.",
        "Include a file, a line and a reproduction for each finding.",
    ]),
    item("test", "Run the smallest relevant test suite", "Project").shows(&[
        "Identify the affected crate and run its focused tests.",
        "Report failures with a minimal command to reproduce them.",
    ]),
    item("explain", "Walk through unfamiliar code", "Personal").shows(&[
        "Trace one example from input to output.",
        "Link the functions that make each decision.",
    ]),
    item(
        "release-notes",
        "Draft notes from recent commits",
        "Personal",
    )
    .shows(&[
        "Group changes since the last tag by their impact on users.",
        "Call out breaking changes and migration steps.",
    ]),
];

const APPROVAL: &[Item] = &[
    item("Deny", "Leave the workspace unchanged", ""),
    item("Allow once", "Run only this command", ""),
];

pub const THEMES: &[Item] = &[
    item("Bare", "Terminal colors", "Native"),
    item("Dusk", "Original layout", "Dark"),
    item("Paper", "Quiet timeline", "Light"),
    item("Studio", "Workspace sidebar", "Dark"),
];

impl Menu {
    pub fn searchable(self) -> bool {
        matches!(
            self,
            Self::Commands | Self::Model | Self::Skills | Self::Files | Self::Resume
        )
    }
}
