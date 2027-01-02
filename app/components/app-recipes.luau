-- Simple's gallery and its prompt search use the same recipes. Component
-- names are suggestions for a window, never imports or grants of access.
type Recipe = {
	id: string,
	title: string,
	prompt: string,
	description: string,
	components: { string },
	plugin: string?,
	start: string?,
	sources: { string },
	terms: string,
	also: string?,
	phrases: { string }?,
}

-- Gallery order doubles as the tie breaker. Search only the vocabulary
-- chosen for each idea: mentioning a missing service in the description
-- shouldn't turn that recipe into a match for it.
local recipes: { Recipe } = {
	{
		id = "tasks", title = "Project board",
		prompt = "Give me a Kanban board for our launch with owners, due dates and a timeline.",
		description = "Switch one local task list between a board grouped by status and a table with a detail inspector. For a linked Gantt chart, keep the tasks in the parent and draw both views from them. Remote updates need a tracker integration.",
		components = { "record-views", "kanban-column", "board-card", "gantt", "month-grid" },
		sources = { "examples/orbit", "examples/plugins/checklist", "examples/plugins/linear" },
		terms = "kanban task todo trello asana jira linear backlog sprint milestone gantt roadmap subtask checklist",
		also = "board card project owner status deadline due date issue tracker priority timeline column attachment",
		phrases = { "to do", "project management", "project board", "issue tracker" },
	},
	{
		id = "records", title = "Linked records",
		prompt = "Build a small database of clients and projects with linked records I can edit.",
		description = "Use record-database for editable linked tables, references, queries and totals. Keep stable IDs. Use record-views for one collection. Data lives in this window. A selected CSV or SQLite file is a separate read-only source.",
		plugin = "data-sources",
		components = { "record-database", "record-views", "data-dashboard", "tabs", "table", "form-grid", "record-card" },
		sources = {},
		terms = "airtable database record inventory relational collection crud csv sqlite timesheet",
		also = "table list editable edit linked connected relation field row column inspector track client",
		phrases = { "notion database", "editable table", "editable list", "data sources", "data source", "track hours", "time entries" },
	},
	{
		id = "planner", title = "Daily planner",
		prompt = "Make a weekly planner with my calendar, a task inbox and notes for today.",
		description = "For a local agenda, tasks and daily notes, offer the Planner plugin. For a custom window, keep tasks and notes in window state. Show system events through calendar-window only with calendar access on Mac.",
		plugin = "planner",
		components = { "day-strip", "task-row", "month-grid", "calendar-window", "text-editor" },
		sources = { "examples/daybook" },
		terms = "planner calendar agenda reminder schedule habit appointment event",
		also = "day daily week weekly month monthly today tomorrow plan task note meeting",
		phrases = { "plan my day", "plan my week", "daily routine" },
	},
	{
		id = "timer", title = "Focus timer",
		prompt = "Give me a Pomodoro timer with short breaks and a countdown to my next deadline.",
		description = "Show the current interval above pause and skip controls, with upcoming deadlines below. Use a host clock and saved end times. Prefer the Focus Timer and Countdown plugins for status line use. Background alerts need host support.",
		start = "Build the window immediately using timer.luau. It uses provider:clock for real focus, breaks and a second independent deadline timer. Keep interval and deadline inputs available before starting. Missing deadline? Collect it in the window. No JavaScript, browser, shell command or plugin is needed.",
		components = { "progress", "slider", "task-row", "month-grid" },
		sources = { "examples/plugins/focus-timer", "examples/plugins/countdown" },
		terms = "timer pomodoro countdown stopwatch",
		also = "focus break interval pause",
	},
	{
		id = "knowledge", title = "Personal knowledge base",
		prompt = "Build a second brain for my notes, saved articles and a wiki with backlinks.",
		description = "Use knowledge-base for a local notebook with wiki links, backlinks, saved searches and a journal. For a file-backed Commonplace vault, offer Commonplace. Keep private vault contents in that app.",
		plugin = "commonplace",
		components = { "knowledge-base", "app-workspace", "tree", "search-field", "prose-editor", "markdown", "record-card" },
		sources = { "apps/moonbase", "apps/commonplace", "examples/plugins/commonplace", "examples/plugins/notes" },
		terms = "note notebook wiki obsidian notion backlink zettelkasten knowledge clipping bookmark vault wikilink",
		also = "source article reference personal library vault markdown tag linked",
		phrases = { "second brain", "knowledge base", "note taking", "linked notes", "daily notes" },
	},
	{
		id = "writing", title = "Writing desk",
		prompt = "Give me a distraction-free writing app with a draft library and a word count.",
		description = "For a private Markdown library with autosave, offer Documents. For a custom writing window, keep drafts in window state, with paragraph focus, typewriter scrolling and a live word count.",
		plugin = "documents",
		components = { "document-row", "prose-editor", "writing-stats", "segmented" },
		sources = { "apps/folio" },
		terms = "writing writer draft manuscript novelist novel journal typewriter prose essay distraction",
		also = "document editor focus library markdown word count page",
		phrases = { "markdown editor", "word processor", "write a book" },
	},
	{
		id = "research", title = "Research spreadsheet",
		prompt = "Compare vendors in a research spreadsheet with prices, sources and a plan beside it.",
		description = "Pin a checklist of questions beside a sheet with one row per candidate. Show a source and last checked date for each result. Leave unknown cells blank until the user or a connected tool supplies evidence.",
		components = { "app-workspace", "spreadsheet", "task-row", "key-values" },
		sources = { "examples/research" },
		terms = "research spreadsheet sheet excel comparison matrix vendor sorrel",
		also = "compare candidate source citation price grid row column cell table plan",
		phrases = { "side by side comparison", "google sheets" },
	},
	{
		id = "mail", title = "Mail inbox",
		prompt = "Make an email client with folders, unread counts and a reading pane.",
		description = "Use mail-workspace for a mailbox with accounts, folders, threads, search and local drafts. For a live Fastmail inbox use account-mail with account approval. Never save private mail in the source or present a draft as sent.",
		components = { "mail-workspace", "account-mail", "listing", "side-nav", "mail-row", "message-header" },
		sources = { "apps/moonmail", "examples/mailbox", "examples/tidings" },
		terms = "mail email inbox webmail fastmail outlook gmail imap correspondence mailbox jmap",
		also = "folder label unread message sender attachment thread reader",
		phrases = { "e mail", "reading pane", "mail client", "mail app", "email client" },
	},
	{
		id = "archive", title = "Message archive",
		prompt = "Search my archived mail and chats by year, sender and attachment.",
		description = "Show a strip of years over search results and open a message alongside its attachments. Use listing with provider:msgvault only for a connected archive and this chat’s searches. Keep private results out of the window source.",
		components = { "listing" },
		sources = { "apps/msgvault", "examples/msgvault" },
		terms = "archive archived mbox",
		also = "search mail email meeting calendar attachment year sender chat message old",
		phrases = { "mail archive", "message history" },
	},
	{
		id = "team-chat", title = "Team chat",
		prompt = "Make a team chat with channels, threaded replies, reactions and a mentions inbox.",
		description = "Use messaging-workspace for channels, search, threaded replies and reactions. Label local conversations. Real delivery and presence require a connected service and the appropriate permissions.",
		components = { "messaging-workspace", "workspace-rail", "channel-row", "message-row", "chat-composer", "thread-panel", "activity-feed" },
		sources = { "examples/chorus" },
		terms = "slack discord teams channel huddle mention reaction threaded zulip irc",
		also = "team group chat workspace reply thread message voice poll",
		phrases = { "team chat", "group chat", "threaded chat", "chat rooms" },
	},
	{
		id = "messages", title = "Private messages",
		prompt = "Make a direct messaging app with conversation bubbles and a contact panel.",
		description = "Use messaging-workspace for direct conversations, contacts, replies and reactions. Keep local drafts separate from delivered messages. Only show live status, calls or encryption when a backend provides them.",
		components = { "messaging-workspace", "conversation-list", "contact-header", "message-thread", "composer", "contact-inspector" },
		sources = { "examples/relay" },
		terms = "messaging messenger imessage signal telegram whatsapp dm sms message",
		also = "conversation contact bubble person private chat direct receipt",
		phrases = { "direct messages", "private chat", "one on one", "1 to 1", "direct messaging", "direct chat" },
	},
	{
		id = "assistant", title = "Chat with an assistant",
		prompt = "Create an AI chat with pinned conversations, project folders and rich answers.",
		description = "Organize recent and pinned conversations by project, with a composer below the transcript and a collapsible pane for the answer’s artifacts. Keep Simple’s own chat for live agents. Custom message bubbles alone cannot start a session.",
		components = { "app-workspace", "tree", "chat-message", "markdown", "composer" },
		sources = { "apps/simple", "examples/parlance", "examples/simple-threads", "examples/plugins/chat-list" },
		terms = "chatgpt chatbot assistant chat",
		also = "conversation agent pinned folder history project answer composer ai streaming",
		phrases = { "ai chat", "chat app", "chat interface" },
	},
	{
		id = "helpdesk", title = "Support desk",
		prompt = "Build a support ticket inbox sorted by priority with the customer conversation alongside.",
		description = "Group tickets by urgency and put the selected request beside its conversation and a checklist of diagnostics. Use local tickets or a dated import. Sending replies or closing remote tickets needs a service connection.",
		components = { "work-list", "priority-icon", "message-thread", "key-values", "record-views" },
		sources = { "examples/helpdesk" },
		terms = "support ticket zendesk intercom triage incident tandem",
		also = "priority queue customer inbox conversation diagnostic request",
		phrases = { "help desk", "service desk", "health check" },
	},
	{
		id = "sales", title = "Sales pipeline",
		prompt = "Give me a CRM with deals by stage and the total value of each column.",
		description = "Group local deals by stage and edit company, owner, value and next step in the inspector. Use linked records and totals for multiple contacts per company. Updating a remote CRM needs its connector.",
		components = { "record-database", "record-views", "kanban-column", "board-card", "kpi-cell", "goal-row" },
		sources = { "examples/pipeline" },
		terms = "crm sales deal opportunity prospect hubspot salesforce tally",
		also = "lead funnel customer contact company stage quarter revenue board pipeline value",
		phrases = { "sales pipeline", "deal flow" },
	},
	{
		id = "leads", title = "Leads and revenue",
		prompt = "Show me a leads report with monthly revenue, conversion rates and lead sources.",
		description = "Compare revenue by month with leads by status. Break down traffic sources and list the deals behind a selected segment. Use a dated export or a connected analytics source and show missing periods as gaps.",
		components = { "data-dashboard", "metric", "bar-chart", "share-bar", "series-chart", "table" },
		sources = { "examples/emberline" },
		terms = "lead revenue conversion funnel attribution",
		also = "crm sale visit source report analytics month monthly status traffic dashboard",
		phrases = { "sales report", "sales analytics" },
	},
	{
		id = "audience", title = "Newsletter and courses",
		prompt = "Track newsletter subscribers, where readers come from and their progress through courses.",
		description = "Pair subscriber growth with referral sources and reading habits. Add a Learn tab with the current course, a lesson grid and progress by week. Use supplied campaign and enrollment data until those services are connected.",
		components = { "tabs", "line-chart", "share-bar", "course-card", "guide-card", "heat-grid" },
		sources = { "examples/audience" },
		terms = "newsletter subscriber readership reader referral course lesson learning inkwell substack",
		also = "growth traffic source audience progress analytics dashboard guide",
	},
	{
		id = "cash", title = "Fund operations",
		prompt = "Plot a 13-week cash forecast against our minimum balance and list pending approvals.",
		description = "Chart weekly cash against a floor, flag the lowest week and queue approvals beside it. Put fundraising progress above a table of funds. Use verified balances or an import. Local approval choices move no money.",
		components = { "forecast-chart", "work-list", "goal-row", "table" },
		sources = { "examples/ledger" },
		terms = "fund finance financial budget cash runway fundraising investor treasury balance expense",
		also = "approval payment forecast floor raise pending week",
		phrases = { "cash flow", "cashflow", "fund operations" },
	},
	{
		id = "compliance", title = "Contracts and compliance",
		prompt = "Track contracts, compliance notices and exceptions due for review this week.",
		description = "Start with deadlines and exceptions. Pair the contract register with a selected notice, its payment details and review history. Track decisions locally. Signing or filing a notice needs an authorized service.",
		components = { "work-list", "record-views", "key-values", "timeline" },
		sources = { "examples/duly" },
		terms = "procurement compliance contract regulatory regulation tender",
		also = "notice payment due deadline exception approval audit register buyer",
	},
	{
		id = "store", title = "Store administration",
		prompt = "Make a store admin with settings tabs and a searchable audit log by user and action.",
		description = "Group settings in a sidebar and keep open pages as tabs. Put actor, action and date filters over a paged activity table. Show imported events or connected store data and keep local settings separate from remote changes.",
		components = { "app-workspace", "settings-nav", "filter-dropdown", "table", "pagination" },
		sources = { "examples/storefront" },
		terms = "store ecommerce shop shopify admin administration",
		also = "audit activity log setting order actor filter history paged",
		phrases = { "audit log", "activity log", "e commerce" },
	},
	{
		id = "dashboard", title = "Personal dashboard",
		prompt = "Build a personal dashboard with rearrangeable charts and cards for several data sources.",
		description = "Connect a filter and a summary chart to the same rows as the detail table. Label sources and show when they were updated. For browsing a local CSV or SQLite file, offer Data Sources. Keep private rows inside that plugin.",
		plugin = "data-sources",
		components = { "data-dashboard", "app-workspace", "dashboard-card", "metric", "line-chart", "table", "picker" },
		sources = { "examples/studio" },
		terms = "dashboard widget kpi chart analytics",
		also = "personal source metric card report overview statistic graph",
		phrases = { "moonframe studio", "personal dashboard" },
	},
	{
		id = "workspace", title = "Tabbed workspace",
		prompt = "Build a workspace with resizable panes, tabs, a sidebar and a bottom panel I can hide.",
		description = "Nest rows, columns and tabs around a central work area. Save divider sizes and tab selections by pane ID. Add a command palette for switching views. Use window-owned content in place of host-only shell mods.",
		components = { "app-workspace", "activity-bar", "side-nav", "command-palette", "status-bar" },
		sources = { "app" },
		terms = "workspace pane tab tabbed dockable resizable dock sidebar docking herdr",
		also = "split panel layout resize side grid",
		phrases = { "moonframe shell", "starter app", "split view", "split screen", "multi pane" },
	},
	{
		id = "code", title = "Code workbench",
		prompt = "Open my coding project with a file tree, code editor and shell side by side.",
		description = "Use project-workspace for a project tree, editor and split terminals with git-workspace as the optional changes pane. Use project-window for a single shell. Both need a Git repository directly inside ~/code, ~/dev, ~/src, ~/Projects or ~/work.",
		start = "When the project is unspecified, open project.luau immediately. Let the user enter the absolute repository folder in the window and explicitly open it there. Do not guess, create or search for a repository or wait for a chat reply. Keep the folder picker accessible when switching projects.",
		components = { "project-workspace", "git-workspace", "project-window", "app-workspace", "code-view" },
		sources = { "examples/workbench", "examples/projects" },
		terms = "ide vscode editor coding",
		also = "file tree code source project folder developer shell terminal",
		phrases = { "code editor", "vs code", "file tree" },
	},
	{
		id = "terminals", title = "Terminal multiplexer",
		prompt = "Make a terminal multiplexer with split shells, tabs and a sidebar of worktrees.",
		description = "Use terminal-workspace for live split shells in named tabs. Pass cwd to switch projects. Use project-workspace for a file tree and editor alongside. Shell availability and persistence after closing depend on the host and backend.",
		plugin = "worktrees",
		components = { "terminal-workspace", "project-workspace", "app-workspace", "terminal", "tree", "diff-view" },
		sources = { "apps/moonmux", "examples/lantern", "examples/trellis", "examples/sessions", "examples/tabbench" },
		terms = "terminal multiplexer tmux iterm ghostty shell console zellij warp",
		also = "tab split pane session command worktree grid process benchmark",
		phrases = { "split terminals", "split shells", "terminal tabs" },
	},
	{
		id = "coding-agents", title = "Coding agents",
		prompt = "Organize parallel coding agents by repo and worktree with changes and a terminal alongside.",
		description = "Use Agent Desk to organize live Simple chats. For a custom project window, put shells and changes beside the active chat. Worktree creation, agent starts and checks require the corresponding tools and access.",
		plugin = "agent-desk",
		components = { "project-workspace", "git-workspace", "app-workspace", "project-window", "chats-window", "diff-view", "checks" },
		sources = { "examples/cairn", "examples/hangar", "examples/pilot", "examples/switchyard", "examples/plugins/worktrees" },
		terms = "worktree acp copilot opencode",
		also = "parallel coding agent session branch repository repo change diff terminal chat claude codex gemini pi",
		phrases = { "coding agent", "coding agents", "parallel agents", "agent workspace", "agent desk", "pi sessions" },
	},
	{
		id = "transcripts", title = "Agent session history",
		prompt = "Search my past Codex and Claude chats by project and open the transcripts.",
		description = "Show activity by date, then a filtered session table with a transcript reader. Use chats-window for supported local histories. A T3 overview needs supplied session data or its own connection. Reading history does not resume an agent.",
		start = "Mount chats-window directly, including when history is still loading. It accepts project and search filters before results arrive. Never copy private history into this file.",
		components = { "chats-window", "t3-sessions", "usage-bar", "pr-badge" },
		sources = { "examples/cinder", "examples/t3-overview" },
		terms = "transcript t3 codex claude gemini",
		also = "session history past chat conversation agent search project cli usage",
		phrases = { "chat history", "agent sessions", "past chats", "t3 code" },
	},
	{
		id = "git", title = "Git history",
		prompt = "Show a Git branch graph with a diff and details for the commit I select.",
		description = "For a supported local project use git-workspace. Leave repository changes to the user through its trusted controls. For supplied history, use commit-graph and diff-view with the selected commit.",
		components = { "git-workspace", "app-workspace", "tree", "commit-graph", "change-tree", "diff-view" },
		sources = { "examples/strata" },
		terms = "git commit branch diff patch merge fork sourcetree gitkraken",
		also = "history repository repo graph log author change checkout",
		phrases = { "source control", "version control" },
	},
	{
		id = "reviews", title = "Code review analytics",
		prompt = "Track pull requests, review findings and CI failures by repository.",
		description = "Put reviews waiting for you above a per-repository breakdown of findings and CI outcomes. Use account-work for connected GitHub pulls. Historical bot metrics require a separate feed or export.",
		components = { "account-work", "metric", "bar-chart", "table", "checks" },
		sources = { "examples/hearth", "examples/plugins/review-queue" },
		terms = "github gitlab pr ci greptile",
		also = "code review bot repository finding issue check failure analytics",
		phrases = { "pull request", "pull requests", "code review", "review queue" },
	},
	{
		id = "agents", title = "Agent fleet",
		prompt = "Show a fleet of agents, their sandboxes and the steps of each failed run.",
		description = "Switch between agent cards and a table. Group sandboxes by project and open a failed run’s steps beside its issue board. Use available chat statuses or a supplied run log. Provisioning and retries need a connected runner.",
		plugin = "agent-desk",
		components = { "app-workspace", "pixel-icon", "cluster-map", "table", "timeline", "record-views" },
		sources = { "examples/tessel", "examples/kiln", "examples/plugins/crew" },
		terms = "agent sandbox fleet crew swarm",
		also = "hub run step workflow automation failure failed retry board project",
		phrases = { "agents hub", "agent hub", "agent runs" },
	},
	{
		id = "automation", title = "Workflow automation",
		prompt = "Build an automation dashboard with workflow templates, recent runs and token usage.",
		description = "Line up run counts, success rate and token use above active workflows and starter templates. Let the bell open a notification drawer. Show a dated log or connected runs. Starting or scheduling work needs an authorized runner.",
		components = { "kpi-cell", "bar-chart", "table", "notification-drawer", "card" },
		sources = { "examples/cadence" },
		terms = "workflow automation zapier n8n automate",
		also = "template run token usage notification success rate dashboard",
	},
	{
		id = "monitoring", title = "Service monitoring",
		prompt = "Monitor CPU, memory, latency and SLA breaches with alerts and a feed of failed runs.",
		description = "Choose a service from a resource map and plot usage and latency against limits. Put breaches above a timestamped run feed. Real telemetry and alerts need a connected source. Label snapshots and stale readings.",
		components = { "system-map", "system-load", "series-chart", "threshold-line", "timeline" },
		sources = { "examples/gantry", "examples/vigil", "examples/plugins/memory-usage" },
		terms = "monitor monitoring observability telemetry infra infrastructure latency uptime sla cpu ram server datadog grafana lag",
		also = "alert service resource usage memory run failure performance dashboard limit",
		phrases = { "system load", "memory usage", "service health" },
	},
	{
		id = "console", title = "CI and alerts console",
		prompt = "Show my GitHub Actions results and Grafana alerts in one quiet log.",
		description = "Use console-window for a live log of what the services the user connected report, with what is wrong now: a page, a narrow panel or a board. They connect GitHub Actions, Grafana, Cloudflare, ntfy or any webhook in Settings, Connections. It fetches events itself, so write none in the file. Draw lines of your own with console-log.",
		start = "Build the window immediately using console.luau. It is live: no sample events, browser, shell command or plugin. If nothing is connected the window says where to, and events_recent reads the same events for you.",
		components = { "console-window", "console-log", "console-problems", "console-board", "console-sources" },
		sources = {},
		terms = "ci webhook ntfy cloudflare notification alert workflow pipeline",
		also = "log console github grafana action failed failure run status event monitoring live",
		phrases = { "github actions", "ci results", "build status", "grafana alerts", "failed builds", "event log" },
	},
	{
		id = "files", title = "File browser",
		prompt = "Give me a Finder-style file browser for Downloads with a preview pane.",
		description = "Use folder-window for live tabs, columns, list or grid and file previews. On Linux and macOS, leave new folders, renames and undo to the user in the browser. The agent cannot read the private listing.",
		components = { "folder-window", "file-columns", "file-preview", "breadcrumbs" },
		sources = { "apps/cabinet" },
		terms = "finder file folder explorer directory downloads",
		also = "browse browser manager preview breadcrumb column path location volume",
		phrases = { "file manager", "file explorer", "open a folder" },
	},
	{
		id = "storage", title = "Disk usage",
		prompt = "Show me what is taking up space on my disk with a treemap I can drill into.",
		description = "Open disk-window at the requested folder. Let the user drill into large boxes and switch to a list. The private scan needs disk access and cannot delete files.",
		components = { "disk-window" },
		sources = {},
		terms = "disk storage treemap daisydisk",
		also = "space folder size full drive large usage",
	},
	{
		id = "launcher", title = "Keyboard launcher",
		prompt = "Make a keyboard launcher with fuzzy search, shortcuts and a calculator.",
		description = "Use a keyboard palette for actions inside the window. Offer Launcher to find installed applications. Only the user chooses what to open. Never infer a system shortcut was registered or run arbitrary commands.",
		plugin = "launcher",
		components = { "command-palette", "key-hints", "search-results" },
		sources = { "apps/mooncast", "apps/mooncast/plugins/calculator" },
		terms = "launcher raycast alfred spotlight calculator hotkey",
		also = "keyboard action command palette shortcut fuzzy search",
		phrases = { "command palette", "quick launch", "app launcher", "installed apps", "installed applications", "global shortcut", "launch apps" },
	},
	{
		id = "maps", title = "Trip planner",
		prompt = "Plan a road trip on a map with stops, photos and driving times.",
		description = "Use map-explorer to search places, save favorites and organize guides. For a single trip use trip-map with named stops. Routing and photos need network access. Only use current location with permission.",
		components = { "map-explorer", "trip-map", "place-card", "route-map" },
		sources = { "apps/moonmap" },
		terms = "map trip route itinerary travel destination roadtrip sightseeing directions driving panorama waypoint",
		also = "stop road place location distance bike walk pin",
		phrases = { "saved places", "walking tour", "city guide" },
	},
	{
		id = "weather", title = "Weather forecast",
		prompt = "Compare the week’s weather for my favorite cities with highs, lows and rain chances.",
		description = "Keep a city picker above seven daily readings and show temperature and rain for the selected day. Use the Weather plugin when available or a dated forecast from an authorized source. Never assume the user’s location.",
		start = "Open trip.luau now. Keep a persistent editable favorite city list and unit switch even before the first forecast. Read app.weather.places when available. Clearly distinguish sample forecasts from live readings and never infer favorites.",
		plugin = "weather",
		components = { "picker", "day-strip", "metric", "series-chart" },
		sources = { "examples/plugins/weather" },
		terms = "weather temperature rainfall precipitation meteorology",
		also = "city rain forecast wind humidity",
	},
	{
		id = "diagram", title = "Diagram editor",
		prompt = "Draw an editable flowchart with labeled arrows and sticky notes on a whiteboard.",
		description = "Give each flow its own page on diagram-board. Connect shapes by stable ID and group annotations on a separate layer. Use local pages unless a shared board is available. The editor includes tools and undo.",
		components = { "diagram-board" },
		sources = { "examples/diagram", "examples/plugins/draw-it", "examples/plugins/excalidraw" },
		terms = "diagram flowchart whiteboard mermaid wireframe figma miro canvas connector mindmap sketch",
		also = "draw shape box arrow sticky node chart flow link",
		phrases = { "mind map", "flow chart", "org chart", "sticky notes" },
	},
	{
		id = "feeds", title = "Feed reader",
		prompt = "Build an RSS reader for my favorite blogs with an article preview.",
		description = "Give feed-reader the requested feed URLs and hide its sidebar beside chat. Let it fetch and open articles. Some feeds publish only a summary and need the browser for the full story.",
		start = "Mount feed-reader directly. Leave follow empty if no URLs were supplied. The reader lets the user enter a blog address before the first feed arrives.",
		components = { "feed-reader" },
		sources = {},
		terms = "rss atom blog news podcast feedly",
		also = "reader article headline subscription feed",
		phrases = { "feed reader", "news reader" },
	},
	{
		id = "music", title = "Music library",
		prompt = "Make a music player with album art, playlists, a queue and synchronized lyrics.",
		description = "Use media-library for albums, tracks, artwork, favorites and a queue. Playback needs permitted local files and the macOS media player with FFmpeg. A remote catalogue needs a separate connection. Do not invent a streaming login.",
		components = { "media-library", "app-workspace", "side-nav", "table", "image-viewer", "transport-bar" },
		sources = { "examples/moonwave" },
		terms = "music spotify song album playlist lyric artist heos sonora jukebox",
		also = "player audio queue streaming library speaker artwork",
		phrases = { "music player", "apple music", "music library" },
	},
	{
		id = "audio", title = "Listening room",
		prompt = "Give me a WAV player with a waveform and listening notes that I can return to.",
		description = "For listening, show a recording list, waveform and saved notes. For recording or editing WAV audio, offer Audio Studio. Only the user can start microphone capture. Check device and file access before promising playback.",
		start = "Build a native Simple window from library.luau. Include a persistent editable listening notebook from the start, a media-library file picker and playback, and waveform tools for supplied data or Audio Studio. Keep notes usable before selecting any file. Do not replace the window with HTML or a browser.",
		plugin = "audio-studio",
		components = { "media-library", "app-workspace", "audio-clip", "waveform-editor", "transport-bar", "text-editor" },
		sources = { "examples/player" },
		terms = "wav audio waveform recording recorder playback mp3 listening microphone dbfs punch",
		also = "clip sound file player note seek pause",
		phrases = { "voice memo", "listening room", "audio player", "audio studio", "voice recorder", "record audio" },
	},
	{
		id = "desktop", title = "Desktop and window manager",
		prompt = "Make a desktop where I can tile windows, maximize one and restore the others.",
		description = "Use desktop-workspace to arrange independent views in one generated window. Offer Window Manager to switch among existing Simple apps and saved windows. Scope both to Simple. Never assume control of unrelated operating system windows.",
		plugin = "window-manager",
		components = { "desktop-workspace", "app-workspace", "desktop-shelf" },
		sources = { "examples/desktop-session", "examples/desktop-workbench" },
		terms = "desktop tiling maximize minimise minimize multitasking",
		also = "switch window arrange tile restore organize saved layout split",
		phrases = { "window manager", "manage windows", "tile windows", "tile my windows", "arrange windows", "organize my windows", "saved windows", "saved uis", "switch between apps", "desktop workspace" },
	},
	{
		id = "shelf", title = "File shelf",
		prompt = "Make a shelf where I can drop files and choose which app should open each one.",
		description = "Use desktop-shelf for typed items, receiver choice and explicit handoffs. A receiver handles only the actions it implements. Removing an item clears its reference. Never claim another app opened a file without a result.",
		components = { "desktop-shelf", "dropzone", "file-card", "picker" },
		sources = { "examples/desktop-shelf", "examples/desktop-provider" },
		terms = "shelf handoff",
		also = "transfer receiver chooser drop file destination",
		phrases = { "open with", "file shelf", "desktop shelf", "drop shelf", "handoff files", "send files between apps" },
	},
	{
		id = "video", title = "Video editor",
		prompt = "Cut my screen recording into a short video with titles and a timeline I can trim.",
		description = "For a multitrack project with a media bin and editable timeline, offer Video Studio. For a single cut or export use clip-editor as the whole window. Playback and export need the macOS media player with FFmpeg. Keep source files unchanged.",
		start = "Start with video.luau. Keep an editable title and trim plan available before import alongside the native clip-editor. Missing footage should still let the user draft the cut. Never claim export until verified.",
		plugin = "video-studio",
		components = { "clip-editor" },
		sources = { "examples/cutaway" },
		terms = "video trim trimming montage imovie editing splice footage multitrack",
		also = "clip cut recording title timeline export movie edit",
		phrases = { "video editor", "edit a video", "cut a video", "video studio", "multi track", "media bin" },
	},
	{
		id = "movies", title = "Movie library",
		prompt = "Make a media center with movie posters, a watch list and a video player.",
		description = "Use media-library for movies, shows, episodes and a watch queue. Playback needs permitted local files and the macOS media player with FFmpeg. Supply timed text for subtitles. A Jellyfin library requires its own authorized connection.",
		components = { "media-library", "media-grid", "image-viewer", "record-views", "video-viewer" },
		sources = { "examples/matinee" },
		terms = "movie cinema jellyfin plex netflix episode poster watchlist television subtitle",
		also = "film show library series streaming player media",
		phrases = { "video player", "media player", "media center", "tv shows", "movie library", "film collection" },
	},
	{
		id = "scanner", title = "Film scanner and live scopes",
		prompt = "Design a film scanner with a live preview, color scopes and a queue of scans.",
		description = "Show the frame source, measured exposure, color scopes and dropped frames with live-instruments. Offer Live Instruments for a synthetic test source. Label simulations and never infer a camera or scanner is connected.",
		plugin = "live-instruments",
		components = { "live-instruments", "video-viewer", "image-viewer", "histogram", "vectorscope", "form-grid", "progress" },
		sources = { "examples/lightbox", "examples/framebench" },
		terms = "scanner scan histogram vectorscope exposure fps camera scopes telemetry",
		also = "film preview frame color benchmark live video",
		phrases = { "live frames", "frame rate", "film negative", "live instruments", "live scopes", "frame monitor" },
	},
	{
		id = "artwork", title = "Artwork and recordings",
		prompt = "Set up a split desk for album artwork, press notes and field recordings.",
		description = "Use desktop-workspace to arrange an artwork proof, press notes and field recordings. Retain selections across layout changes. Use only permitted assets and enable playback only for real audio sources.",
		components = { "desktop-workspace", "image-viewer", "text-editor", "audio-clip" },
		sources = { "examples/meridian" },
		terms = "artwork sleeve proof magnifier",
		also = "print recording field art press zoom",
		phrases = { "low tide", "field recordings", "press notes" },
	},
	{
		id = "torrents", title = "Torrent dashboard",
		prompt = "Show my torrents with download speed, seeding ratio and tracker status.",
		description = "For live transfers offer Downloads. The user connects to their own qBittorrent server inside the plugin. Keep credentials and transfer data there. Use the local simulator for a custom dashboard with clearly labeled sample data.",
		plugin = "downloads",
		components = { "side-nav", "table", "progress", "sparkline", "key-values" },
		sources = { "examples/riptide" },
		terms = "torrent bittorrent qbittorrent libtorrent seeding magnet seedbox",
		also = "transfer tracker peer download upload ratio speed vpn server client",
		phrases = { "download manager", "torrent client", "torrent dashboard", "download queue", "transfer speeds", "seed ratio" },
	},
	{
		id = "gallery", title = "App gallery",
		prompt = "Create a gallery of app screenshots with a bento grid for comparing layouts.",
		description = "Lay out preview cards by category. Open a larger image on selection and compare two versions side by side. Use supplied screenshots or clearly labeled samples. Launching another app needs host support.",
		components = { "card", "image-viewer", "lightbox", "app-workspace" },
		sources = { "examples/demo", "examples/stage" },
		terms = "gallery bento showcase screenshot mockup catalogue catalog",
		also = "example component tile variant preview compare grid",
		phrases = { "moonframe demos", "design system", "component library", "app demos" },
	},
	{
		id = "inspector", title = "Interface inspector",
		prompt = "Make a layout playground where I can inspect a row and adjust its spacing live.",
		description = "Use ui-inspector for a selectable preview, tree, property edits, explanations and undo. Inspect the supplied model only. For the running app itself, Developer Mode builds have Inspect Element. Never read another window’s private state.",
		components = { "ui-inspector", "app-workspace", "tree", "form-grid", "slider", "diff-view" },
		sources = { "examples/property-inspector", "examples/live-studio", "examples/live-explorer" },
		terms = "inspector playground devtools inspect",
		also = "property layout preview spacing live style",
		phrases = { "property editor", "live studio", "inspect element", "inspect a row", "layout playground", "edit spacing", "edit properties", "inspect layout", "layout inspector" },
	},
	{
		id = "machines", title = "Virtual machines",
		prompt = "Let me switch between virtual machines and watch the selected desktop beside the chat.",
		description = "Put a machine list next to the live screen and use its built-in Take control action for input. Only show machines exposed by the VMs plugin. Without the machines provider there is no screen to display.",
		start = "Build machines.luau now. Keep a persistent machine name filter and preferred desktop name available before the plugin connects. Only mount machine-screen for the selected published machine. Never invent a VM or start one automatically.",
		plugin = "machines",
		components = { "app-workspace", "side-nav", "machine-screen" },
		sources = { "examples/plugins/machines" },
		terms = "vm vms hypervisor",
		also = "machine desktop remote screen virtual",
		phrases = { "virtual machine", "virtual machines", "remote desktop" },
	},
	{
		id = "providers", title = "Data source comparison",
		prompt = "Compare two API responses side by side with request status and a diff.",
		description = "Pair two response panes with one input and separate loading and error states. Highlight mismatched fields below. Use supplied payloads or an authorized connection. A window cannot install a native or WebAssembly provider.",
		components = { "app-workspace", "key-values", "code-view", "diff-view", "error-state" },
		sources = { "examples/host", "examples/portable", "examples/capability-provider", "examples/http-provider" },
		terms = "api payload wasm webassembly provider",
		also = "compare response request endpoint http json",
		phrases = { "api client", "api responses" },
	},
}

local function clean(text: string): string
	local words = string.gsub(string.lower(text), "%W+", " ")
	return (string.gsub(string.gsub(words, "^ ", ""), " $", ""))
end

local function singular(word: string): string
	if string.sub(word, -1) ~= "s" then
		return word
	end
	if string.match(word, "ies$") then
		return string.sub(word, 1, -4) .. "y"
	end
	if #word > 3 and word ~= "news" and string.match(word, "[^su]s$") then
		return string.sub(word, 1, -2)
	end
	return word
end

-- Index once. A topic is enough on its own, context words need a pair
-- ("due dates"). Count a word once however often a long prompt repeats it.
local topic = 2
local names: { [string]: number } = {}
local words: { [string]: { [number]: number } } = {}
local phrases: { [string]: number } = {}

local function index(at: number, terms: string, weight: number)
	for word in string.gmatch(terms, "%w+") do
		local key = singular(word)
		local matches = words[key] or {}
		matches[at] = math.max(matches[at] or 0, weight)
		words[key] = matches
	end
end

-- An exact search always finds these names. In ordinary sentences, let
-- the rest of the request decide what "make a simple demo" means.
local common = {
	-- keep-sorted start
	app = true,
	demo = true,
	host = true,
	notes = true,
	player = true,
	portable = true,
	projects = true,
	sessions = true,
	simple = true,
	stage = true,
	studio = true,
	worktrees = true,
	-- keep-sorted end
}

for at, recipe in recipes do
	names[clean(recipe.id)] = at
	names[clean(recipe.title)] = at
	index(at, recipe.terms, topic)
	index(at, recipe.also or "", 1)
	for _, phrase in recipe.phrases or {} do
		phrases[" " .. phrase .. " "] = at
	end
	for _, source in recipe.sources do
		local name = clean(string.match(source, "[^/]+$") or source)
		names[name] = at
		if not common[name] then
			phrases[" " .. name .. " "] = at
		end
	end
	table.freeze(recipe.sources)
	table.freeze(recipe.components)
	if recipe.phrases then
		table.freeze(recipe.phrases)
	end
	table.freeze(recipe)
end

local function search(query: string, limit: number?): { Recipe }
	local count = math.min(#recipes, math.floor(limit or #recipes))
	local result: { Recipe } = {}
	if count < 1 then
		return result
	end
	if not string.find(query, "%S") then
		table.move(recipes, 1, count, 1, result)
		return result
	end

	local text = clean(query)
	local scores: { [number]: number } = {}
	local seen: { [string]: boolean } = {}
	for word in string.gmatch(text, "%w+") do
		local key = singular(word)
		local matches = words[key]
		if not matches or seen[key] then
			continue
		end
		seen[key] = true
		for at, weight in matches do
			scores[at] = (scores[at] or 0) + weight
		end
	end
	local padded = " " .. text .. " "
	for phrase, at in phrases do
		if string.find(padded, phrase, 1, true) then
			scores[at] = (scores[at] or 0) + 5
		end
	end
	local exact = names[text]
	if exact then
		scores[exact] = math.huge
	elseif not next(scores) and #text >= 4 and not string.find(text, " ", 1, true) then
		-- While typing in the gallery, match the start of a name or topic.
		-- Never expand fragments in a longer prompt.
		for name, at in names do
			if string.find(name, text, 1, true) == 1 then
				scores[at] = topic
			end
		end
		for word, matches in words do
			if string.find(word, text, 1, true) ~= 1 then
				continue
			end
			for at, weight in matches do
				if weight >= topic then
					scores[at] = weight
				end
			end
		end
	end

	local ranked: { number } = {}
	for at, score in scores do
		if score >= topic then
			table.insert(ranked, at)
		end
	end
	table.sort(ranked, function(a: number, b: number): boolean
		return if scores[a] == scores[b] then a < b else scores[a] > scores[b]
	end)
	for i = 1, math.min(count, #ranked) do
		table.insert(result, recipes[ranked[i]])
	end
	return result
end

return component {
	title = "App Recipes",
	category = "Data",
	icon = "book-open",
	description = "Searchable ideas for apps to build in Simple.",
	when = "In Simple’s prompt and example gallery.",
	props = {
		["query"] = "App name or request. Empty lists the gallery in order.",
		["limit"] = "Maximum number of recipes, best matches first.",
	},
	example = { shows = true, query = "Kanban" },
	build = function(props: { query: string, limit: number?, shows: boolean? }): any
		if props.shows then
			return ui.text { recipes[1].prompt, tone = "muted", wrap = true }
		end
		return search(props.query, props.limit)
	end,
}
