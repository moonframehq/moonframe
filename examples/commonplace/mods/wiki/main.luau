-- The wiki panel (the Workspace layout's right pane): Karpathy's loop over
-- the vault. Ingest a raw/ source, Ask with "file back", Brief (an HTML
-- briefing on a topic, plans/commonplace.md 7.3) and Lint, each run by a
-- coding agent through the built-in `acp` provider in the vault's folder
-- and kept to wiki/, briefings/ and index.md (providers/acp `within`). The notes
-- provider brackets each run (`wiki = { begin }` and `{ finish }`): it adds
-- the log.md entry, commits the run as one change, and takes back what the
-- agent may not change as proposals. Each run then opens for review, with
-- accept, reject or undo for the whole of it. What the engine finds itself
-- (links to nowhere, orphans, pages with no source or an old check) shows
-- below, from the provider's `lint` view.

local agent_run = use "agent-run"
local chat_markdown = use "chat-markdown"
local dialog = use "dialog"
local diff_view = use "diff-view"
local icon_button = use "icon-button"

type Run = { wiki: string, acp: string?, op: string, title: string, question: string?, drafts: string?, briefing: string? }

type State = {
	views: { [string]: any },
	question: string,
	-- The source picker under Ingest is open.
	picking: boolean,
	-- The run going, from `begin` to `finish`.
	run: Run?,
	-- Set as the mod loads: the next list of runs says whether `run` is
	-- still going.
	checking: boolean?,
	-- A question's answer, to read and file back.
	answer: { question: string, text: string }?,
	-- The run shown in the review dialog, and whether its diffs are asked
	-- for whole (each is cut at 400 lines until then).
	review: string?,
	full_review: boolean?,
	-- Every run listed, not only the newest.
	all_runs: boolean?,
	-- The vault and today, as the notes provider last said (an update has
	-- no `app`).
	vault: string?,
	today: string?,
	notice: { text: string, tone: string? }?,
}

local COMMON = [==[
You keep the wiki of Commonplace, the user's second brain: a folder of markdown notes (Obsidian's format) that is your working folder. Read AGENTS.md at its root first.

Who writes what:
- You write only pages under wiki/ and index.md. You cannot run commands.
- Never edit log.md: the app adds this run's entry and commits the run as one change.
- Never edit notes/, journal/, inbox.md, raw/ or anything else. To change one of the user's pages, write the whole new page under the `drafts` folder from the context, at the page's own path (`<drafts>/notes/Cameras.md`); it becomes a proposal the user reviews.
- In index.md, add lines under a `## Category` heading as `- [[Page]]: one-line summary`. Never reword or remove lines you did not write.
- Keep every page's frontmatter and its `id`.

Provenance, on every wiki page you create or change:
- Each claim ends with a link to the raw/ source it came from, written as a path wikilink: [[raw/Source name]].
- The frontmatter has `checked: <today>` (`today` is in the context) and `sources:`, a list of those [[raw/...]] links.
- Link related pages with [[Page]] wikilinks; one concept per page, named with a plain title.

End with a short answer in Markdown that names the pages you changed as [[Title]] links.]==]

local INGEST = [==[


This run ingests the source `source` (in the context): read it, write a page summarizing it in wiki/, update the entity and concept pages it touches (creating those missing), link them to each other, and list new pages in index.md.]==]

local ASK = [==[


This run answers the user's question, which follows. Read index.md first, then the wiki pages it points to, then the raw/ sources to check them. Write nothing: this run only answers. Cite each claim with a [[wiki page]] or a [[raw/source]] link. Reply with the answer alone, written for the user to keep: no notes on what you read, changed or did not change, since the user may file it back into the wiki as a page.]==]

-- How a briefing is written: the brief run's whole work, and lint's report.
local BRIEFING = [==[
A briefing is a designed report the user reads in the app, in two files at the path `briefing` from the context (it has no extension):
- `<briefing>.html`: one self-contained HTML document. Put all CSS in a <style> element in <head>, and draw any chart as inline <svg>. No <script>, no external stylesheets, fonts or images (they are not loaded): a picture is inline SVG or a data: URL. Support light and dark with `@media (prefers-color-scheme: dark)`. Keep it readable at 600 to 900 pixels wide. Cite the vault's notes as <a href="note:Page title">…</a> (or write [[Page title]] in the text); cite the web with https links.
- `<briefing>.md`: its companion note. Frontmatter: `type: briefing`, `title:` (the briefing's title), `sources:` (a list of "[[...]]" links to every note and raw/ source it cites), `prompt:` (what was asked); then a summary of the briefing in a few sentences of Markdown, with [[links]] to the main pages.
Write nothing else under briefings/.]==]

local LINT = [==[


This run lints the wiki. The engine already found the mechanical problems, in the context as `findings`: `orphans` (wiki pages nothing links to), `unresolved` (links to pages that don't exist), `unsourced` (wiki pages linking no raw/ source), `stale` (pages whose `checked:` date is missing or older than `stale_days`). Fix what you can in wiki/: link orphans from related pages, create pages for concepts that are linked but missing, add the missing source links, check stale pages against their sources and update `checked:`. Then look for what only reading finds: contradictions between pages, and claims a newer source overturns. Propose fixes to pages outside wiki/. Then write the report of what you found and changed as a briefing: the wiki's health at a glance (counts of each finding, a small chart), then each finding with links to its pages. End with a short report of what you found and changed.

]==] .. BRIEFING

local BRIEF = [==[


This run writes a briefing on the topic that follows. Read index.md first, then search the vault (wiki/, notes/, journal/, raw/) for what bears on the topic, and read it. Write only the briefing: what the vault says, organized for the user to read in a few minutes, with every claim cited. Do not change any other page. End with one or two sentences on what the briefing covers.

]==] .. BRIEFING

local OPS = {
	brief = { label = "Brief", icon = "newspaper" },
	ingest = { label = "Ingest", icon = "file-input" },
	query = { label = "Ask", icon = "message-circle" },
	lint = { label = "Lint", icon = "list-checks" },
}

local function watches(state: State, again: boolean?): { any }
	local sends: { any } = {
		{ to = "provider:notes", msg = { watch = { id = "lint", kind = "lint" } } },
		{ to = "provider:notes", msg = { watch = { id = "runs", kind = "wiki-runs" } } },
		{ to = "provider:notes", msg = { watch = { id = "log", kind = "note", path = "log.md" } } },
		{ to = "provider:notes", msg = { watch = { id = "raw", kind = "list", folder = "raw", limit = 200 } } },
	}
	if state.review then
		table.insert(sends, { to = "provider:notes", msg = { watch = { id = "review", kind = "wiki-run", run = state.review, full = state.full_review == true } } })
	end
	if again then
		for _, send in sends do
			send.msg.again = true
		end
	end
	return sends
end

local function find_run(app: any, id: string?): any
	for _, run in (app.acp and app.acp.runs) or {} do
		if run.id == id then
			return run
		end
	end
	return nil
end

-- The running agent in one line: what it does now and how far it got.
-- Cheaper than the whole `agent-run` card, which this view would draw again
-- on every update the acp provider publishes; that card shows only when
-- the run asks something.
local function run_line(run: any): Element
	local count = run.tool_count or 0
	local tools = run.tools or {}
	local last = tools[#tools]
	local doing = if last then last.title elseif run.status == "starting" then "Starting…" else "Thinking…"
	return ui.row {
		gap = "small",
		align = "center",
		ui.icon { name = "loader-circle", spin = true, size = "small", class = "muted" },
		ui.row { grow = true, gap = "none", ui.text { doing, class = "muted small", truncate = true } },
		count > 0 and ui.text { `{count} {if count == 1 then "step" else "steps"}`, class = "muted small" },
	}
end

-- `[[Page]]` links as links the layout opens, as the chat draws them.
local function wikify(text: string): string
	local out = string.gsub(text, "%[%[([^%]|]+)|([^%]]+)%]%]", "[%2](<note:%1>)")
	out = string.gsub(out, "%[%[([^%]]+)%]%]", "[%1](<note:%1>)")
	return out
end

-- log.md's entries, `## [YYYY-MM-DD] op | title`, newest first.
local function log_entries(text: string): { any }
	local out: { any } = {}
	for day, op, title in string.gmatch(text, "## %[(%d%d%d%d%-%d%d%-%d%d)%] (%a+) | ([^\n]*)") do
		table.insert(out, 1, { day = day, op = op, title = title })
	end
	return out
end

-- The provider's diff lines as `diff-view` hunks: a skip starts another.
local function hunks(lines: { any }): { any }
	local out: { any } = {}
	local current: any = { lines = {} }
	local old, new = 1, 1
	for _, line in lines do
		if line.tag == "more" then
			if #current.lines > 0 then
				table.insert(out, current)
			end
			current = { header = `… {line.line}, not shown`, lines = {} }
		elseif line.tag == "skip" then
			if #current.lines > 0 then
				table.insert(out, current)
			end
			current = { header = `… {line.line}`, lines = {} }
			local skipped = tonumber(string.match(line.line, "^(%d+)")) or 0
			old += skipped
			new += skipped
		elseif line.tag == "insert" then
			table.insert(current.lines, { kind = "add", new = new, text = line.line })
			new += 1
		elseif line.tag == "delete" then
			table.insert(current.lines, { kind = "del", old = old, text = line.line })
			old += 1
		else
			table.insert(current.lines, { kind = "ctx", old = old, new = new, text = line.line })
			old += 1
			new += 1
		end
	end
	if #current.lines > 0 then
		table.insert(out, current)
	end
	return out
end

local CHANGE = { added = "A", modified = "M", deleted = "D" }

local function begin(state: State, op: string, title: string, extra: { [string]: any })
	state.notice = nil
	state.picking = false
	state.run = { wiki = "", op = op, title = title, question = extra.question }
	return state, { { to = "provider:notes", msg = { wiki = { begin = { op = op, title = title } }, id = "wiki-begin" } } }
end

-- The agent's run, once the provider has bracketed it.
local function start_agent(state: State, msg: any)
	local run = state.run :: Run
	run.wiki = msg.run
	run.drafts = msg.drafts
	run.briefing = msg.briefing
	local context: { [string]: any } = { today = state.today, drafts = run.drafts, briefing = run.briefing }
	local instructions = COMMON
	local words = run.title
	if run.op == "ingest" then
		instructions ..= INGEST
		context.source = run.title
		words = `Ingest {run.title}`
	elseif run.op == "query" then
		instructions ..= ASK
		words = run.question or run.title
	elseif run.op == "brief" then
		instructions ..= BRIEF
		words = `Brief me on {run.title}`
	else
		instructions ..= LINT
		context.findings = state.views.lint
		words = "Lint the wiki"
	end
	return state, { { to = "provider:acp", msg = {
		start = words,
		id = "wiki-agent",
		cwd = state.vault,
		instructions = instructions,
		context = context,
	} } }
end

local function finish(state: State, abandon: boolean?)
	local run = state.run
	if not run or run.wiki == "" then
		state.run = nil
		return state, {}
	end
	return state, { { to = "provider:notes", msg = { wiki = { finish = run.wiki, abandon = abandon }, id = "wiki-finish" } } }
end

local function open_review(state: State, id: string, full: boolean?)
	state.review = id
	state.full_review = full == true
	state.views.review = nil
	return state, { { to = "provider:notes", msg = { watch = { id = "review", kind = "wiki-run", run = id, full = full == true }, again = true } } }
end

local function section(label: string, empty: string, rows: { Element }): Element
	return ui.column { gap = "small", ui.text { label, class = "section-label" }, #rows == 0 and ui.text { empty, class = "muted small" }, table.unpack(rows) }
end

local function page_rows(list: { any }?, limit: number): { Element }
	local rows: { Element } = {}
	for index, page in list or {} do
		if index > limit then
			break
		end
		table.insert(rows, ui.row { class = "ref", msg = { open = page.path }, tooltip = page.path, ui.text { page.title, class = "small", truncate = true } })
	end
	return rows
end

local STATUS_TONE = { review = "warning", accepted = "success", rejected = "muted", undone = "muted", interrupted = "danger" }

local RUNS_SHOWN = 6

local function runs_list(state: State): { Element }
	local rows: { Element } = {}
	local all = (state.views.runs or {}).rows or {}
	for index, run in all do
		-- The newest few, and any still waiting on the person.
		if index > RUNS_SHOWN and not state.all_runs and run.status ~= "review" then
			continue
		end
		table.insert(
			rows,
			ui.row {
				class = "ref",
				align = "center",
				msg = { review = run.id },
				tooltip = "Review what this run changed",
				ui.text { run.op, class = "small wiki-op" },
				ui.row { grow = true, gap = "none", ui.text { run.title, class = "small", truncate = true } },
				ui.badge { run.status, tone = (STATUS_TONE[run.status] or "muted") :: any },
			}
		)
	end
	if #all > RUNS_SHOWN then
		table.insert(rows, ui.row {
			class = "ref",
			msg = "all-runs",
			ui.text { if state.all_runs then "Show fewer" else `Show all {#all} runs`, class = "muted small" },
		})
	end
	return rows
end

local function actions(state: State, raw: { any }): Element
	local busy = state.run ~= nil
	local sources: { Element } = {}
	for _, row in raw do
		table.insert(sources, ui.row { class = "wiki-source", msg = { ingest = row.path }, ui.icon { "file-text", class = "muted" }, ui.text { row.title, class = "small", truncate = true } })
	end
	return ui.column {
		gap = "small",
		ui.row {
			gap = "small",
			ui.popover {
				open = state.picking,
				dismiss = "pick-close",
				side = "bottom",
				align = "start",
				width = 280,
				content = ui.column {
					class = "wiki-picker",
					ui.text { "Ingest a source from raw/", class = "section-label" },
					#sources == 0 and ui.text { "raw/ holds no sources yet.", class = "muted small", wrap = true },
					ui.column { gap = "none", scroll = true, max_height = 320, table.unpack(sources) },
				},
				ui.button { "Ingest", icon = "file-input", small = true, disabled = busy, msg = "pick" },
			},
			ui.button { "Lint", icon = "list-checks", small = true, disabled = busy, msg = "lint" },
			ui.button {
				"Brief me",
				icon = "newspaper",
				small = true,
				disabled = busy or string.match(state.question, "%S") == nil,
				tooltip = "A briefing on what you typed below, as an HTML report",
				msg = { ask = true, brief = true },
			},
		},
		ui.input {
			id = "wiki-ask",
			value = state.question,
			placeholder = if busy then "The agent is working…" else "Ask the wiki, or brief me on…",
			change = { question = true },
			submit = { ask = true },
			disabled = busy,
		},
	}
end

local function answer_card(state: State): Element?
	local answer = state.answer
	if not answer then
		return nil
	end
	return ui.column {
		class = "wiki-answer",
		ui.text { answer.question, weight = "semibold", size = "small", wrap = true },
		-- The question heads the card: a title the answer gives itself is
		-- a section of it.
		chat_markdown { text = wikify((string.gsub(answer.text, "^%s*# ", "### ", 1))), link = "link" },
		ui.row {
			gap = "small",
			ui.spacer(),
			ui.button { "Dismiss", variant = "ghost", small = true, msg = "dismiss-answer" },
			ui.button { "File back", icon = "book-plus", variant = "primary", small = true, msg = "file-back", disabled = state.run ~= nil },
		},
	}
end

-- The ids of the proposals the review shows: accepting applies only those,
-- so one the run gained since stays pending.
local function reviewed_ids(run: any): { string }
	local ids = {}
	for _, proposal in run.proposals or {} do
		if not proposal.applied and type(proposal.id) == "string" then
			table.insert(ids, proposal.id)
		end
	end
	return ids
end

local function review_dialog(state: State): Element
	local run: any = state.views.review or {}
	local body: { Element } = {}
	for _, warning in run.warnings or {} do
		table.insert(body, ui.text { `⚠ {warning}`, tone = "warning", size = "small" })
	end
	for _, page in run.pages or {} do
		table.insert(body, diff_view { path = page.path, status = CHANGE[page.change] or "M", hunks = page.hunks or {} })
	end
	if #(run.proposals or {}) > 0 then
		table.insert(body, ui.text { "Proposed changes to your pages", class = "section-label" })
		for _, proposal in run.proposals do
			local status = if proposal.applied then "applied" elseif run.status == "review" then "waiting for you" else "not applied"
			table.insert(body, ui.text { `{proposal.path} · {status}`, size = "small", tone = "muted" })
			table.insert(body, diff_view { path = proposal.path, status = if proposal.new then "A" else "M", hunks = proposal.hunks or {} })
		end
	end
	if run.missing then
		table.insert(body, ui.text { "This run is no longer kept.", class = "muted small" })
	elseif not run.id then
		table.insert(body, ui.text { "Loading…", class = "muted small" })
	end
	local cut = false
	for _, list in { run.pages or {}, run.proposals or {} } do
		for _, item in list do
			cut = cut or item.truncated == true
		end
	end
	local buttons: { any } = { { label = "Close", msg = "close-review", variant = "ghost" } }
	if run.status == "review" and cut then
		-- Accepting what the person could not see is not offered: the rest
		-- of each long diff comes first.
		buttons = {
			{ label = "Reject run", msg = { reject = run.id }, variant = "danger" },
			{ label = "Close", msg = "close-review", variant = "ghost" },
			{ label = "Show the whole diff to accept", msg = { full_review = run.id }, variant = "primary" },
		}
	elseif run.status == "review" then
		buttons = {
			{ label = "Reject run", msg = { reject = run.id }, variant = "danger" },
			{ label = "Close", msg = "close-review", variant = "ghost" },
			{ label = if #(run.proposals or {}) > 0 then "Accept, with proposals" else "Accept", msg = { accept = run.id, reviewed = reviewed_ids(run) }, variant = "primary" },
		}
	elseif run.status == "accepted" then
		buttons = {
			{ label = "Undo run", msg = { undo = run.id }, variant = "danger" },
			{ label = "Close", msg = "close-review", variant = "primary" },
		}
	end
	return dialog {
		open = state.review ~= nil,
		dismiss = "close-review",
		title = if run.op then `{run.op}: {run.title}` else "Run",
		subtitle = if run.day then `{run.day} · {run.status} · {#(run.pages or {})} pages` else nil,
		icon = "book-open",
		size = "large",
		buttons = buttons,
		note = if run.status == "review" then "Accept keeps the run; reject takes all of it back" else nil,
		ui.column { gap = "normal", scroll = true, height = 520, table.unpack(body) },
	}
end

return mod {
	title = "Wiki",
	subscribe = { "provider/notes" },

	styles = {
		[".wiki-op"] = { color = "accent", weight = "medium" },
		[".wiki-answer"] = { gap = 8, padding = 12, radius = 10, background = "background/60", border = true, border_color = "border" },
		[".wiki-picker"] = { gap = 8, padding = 10 },
		[".wiki-source"] = { gap = 8, padding = { 6, 8 }, radius = 6 },
		[".wiki-source:hover"] = { background = "list-hover" },
	},

	init = function(previous: State?): (State, { any })
		local state: State = if type(previous) == "table" then previous else { views = {}, question = "", picking = false }
		state.views = {}
		state.picking = false
		state.notice = nil
		if type(state.question) ~= "string" then
			state.question = ""
		end
		-- A run survives the mod reloading (the agent goes on in the acp
		-- provider), so its end is still recorded; one the app quit during
		-- was cut short, and the provider kept it for review as the vault
		-- opened. The first list of runs tells which.
		if state.run and state.run.wiki == "" then
			state.run = nil
		end
		state.checking = state.run ~= nil
		return state, watches(state, true)
	end,

	update = function(state: State, msg)
		if msg == "pick" then
			state.picking = not state.picking
			return
		elseif msg == "pick-close" then
			state.picking = false
			return
		elseif msg == "lint" and not state.run then
			return begin(state, "lint", "wiki", {})
		elseif msg == "dismiss-answer" then
			state.answer = nil
			return
		elseif msg == "file-back" and state.answer then
			local answer = state.answer :: any
			return state, { { to = "provider:notes", msg = { wiki = { file_back = { question = answer.question, answer = answer.text } }, id = "wiki-file-back" } } }
		elseif msg == "all-runs" then
			state.all_runs = not state.all_runs
			return
		elseif msg == "close-review" then
			state.review = nil
			state.full_review = nil
			state.views.review = nil
			return state, { { to = "provider:notes", msg = { unwatch = "review" } } }
		elseif msg == "stop" and state.run and state.run.acp then
			return state, { { to = "provider:acp", msg = { cancel = state.run.acp } } }
		end
		if type(msg) ~= "table" then
			return
		end
		if type(msg.save_widget) == "table" then
			-- "Save to note" on an agent's widget in the chat: the answer
			-- holding it filed back as a wiki page. A widget the person ran
			-- there runs in the page too (kept by its hash).
			local widget = msg.save_widget
			local sends: { any } = { { to = "provider:notes", msg = { wiki = { file_back = { question = widget.question, answer = widget.answer } }, id = `wiki-widget:{widget.id or ""}` } } }
			if type(widget.hash) == "string" then
				table.insert(sends, 1, { to = "provider:notes", msg = { live_approve = widget.hash } })
			end
			return state, sends
		end
		if msg.view then
			if msg.view == "review" and type(msg.data) == "table" then
				-- Turned into the diff view's hunks once, as the run arrives,
				-- not each time the dialog draws.
				for _, list in { msg.data.pages or {}, msg.data.proposals or {} } do
					for _, item in list do
						item.hunks = hunks(item.diff or {})
						item.diff = nil
					end
				end
			end
			state.views[msg.view] = msg.data
			if msg.view == "log" then
				-- Parsed as it arrives, not on every draw.
				state.views.entries = log_entries((msg.data or {}).text or "")
			end
			if msg.view == "runs" and state.checking then
				state.checking = nil
				local going = false
				for _, row in (msg.data or {}).rows or {} do
					going = going or (state.run ~= nil and row.id == state.run.wiki and row.status == "running")
				end
				if not going then
					state.run = nil
				end
			end
			return
		elseif msg.topic == "provider/notes" then
			local notes = msg.value or {}
			state.vault = notes.vault and notes.vault.path
			state.today = notes.today
			return
		end
		if msg.question then
			state.question = msg.value or ""
			return
		elseif msg.ask and not state.run then
			local words = string.match(msg.value or state.question, "^%s*(.-)%s*$") or ""
			if words == "" then
				return
			end
			state.question = ""
			state.answer = nil
			-- "Brief me on X" (or the Brief button) asks for a briefing.
			local topic: string? = if msg.brief then words else string.match(words, "^[Bb]rief me on%s+(.+)$") or string.match(words, "^[Bb]rief:%s*(.+)$")
			if topic then
				return begin(state, "brief", topic, {})
			end
			return begin(state, "query", words, { question = words })
		elseif msg.ingest and not state.run then
			return begin(state, "ingest", msg.ingest, {})
		elseif msg.review then
			return open_review(state, msg.review)
		elseif msg.full_review then
			return open_review(state, msg.full_review, true)
		elseif msg.accept or msg.reject or msg.undo then
			local verb = if msg.accept then "accept" elseif msg.reject then "reject" else "undo"
			return state, { { to = "provider:notes", msg = { wiki = { [verb] = msg[verb], reviewed = msg.reviewed }, id = "wiki-decide" } } }
		elseif msg.open then
			return state, { { to = "workspace", msg = { open = msg.open } } }
		elseif msg.create then
			return state, { { to = "workspace", msg = { create = msg.create } } }
		elseif msg.msg == "link" then
			return state, { { to = "workspace", msg = msg } }
		end
		if msg.reply == "wiki-begin" then
			if not msg.ok then
				state.run = nil
				state.notice = { text = msg.error or "The run could not start.", tone = "danger" }
				return
			end
			return start_agent(state, msg)
		elseif msg.reply == "wiki-agent" and msg.action == "start" then
			if not msg.ok then
				state.notice = { text = msg.error or "The agent could not start.", tone = "danger" }
				return finish(state, true)
			end
			if state.run then
				state.run.acp = msg.run
			end
		elseif msg.reply == "wiki-agent" and msg.action == "finished" then
			local run = state.run
			if run and run.op == "query" and type(msg.message) == "string" and msg.message ~= "" then
				state.answer = { question = run.question or run.title, text = msg.message }
			end
			if not msg.ok and msg.status ~= "cancelled" then
				state.notice = { text = msg.error or "The agent stopped early.", tone = "warning" }
			end
			return finish(state, not msg.ok)
		elseif msg.reply == "wiki-finish" then
			local briefing = state.run and state.run.briefing
			state.run = nil
			if not msg.ok then
				state.notice = { text = msg.error or "The run could not be recorded.", tone = "danger" }
			elseif msg.record and msg.record.status == "review" then
				local sends: { any } = {}
				-- The briefing it wrote opens beside the review.
				for _, page in msg.record.pages or {} do
					if briefing and page.path == `{briefing}.md` then
						table.insert(sends, { to = "workspace", msg = { open = page.path } })
					end
				end
				local _, review = open_review(state, msg.record.id)
				table.move(review, 1, #review, #sends + 1, sends)
				return state, sends
			elseif msg.record then
				state.notice = { text = `{msg.record.op}: nothing to review` }
			end
		elseif msg.reply == "wiki-file-back" then
			if msg.ok then
				state.answer = nil
				state.notice = { text = `Filed back as {msg.path}` }
				return state, { { to = "workspace", msg = { open = msg.path } } }
			end
			state.notice = { text = msg.error or "Could not file it back.", tone = "danger" }
		elseif type(msg.reply) == "string" and string.sub(msg.reply, 1, 12) == "wiki-widget:" then
			-- A chat widget's save: the chat hears how it went, and the
			-- page opens once filed.
			local sends: { any } = { { to = "chat", msg = { widget_saved = string.sub(msg.reply, 13), ok = msg.ok == true, error = msg.error } } }
			if msg.ok and msg.path then
				table.insert(sends, { to = "workspace", msg = { open = msg.path } })
			end
			return state, sends
		elseif msg.reply == "wiki-decide" then
			state.notice = if msg.ok
				then { text = if #(msg.warnings or {}) > 0 then table.concat(msg.warnings, "; ") else `Run {msg.record.status}`, tone = if #(msg.warnings or {}) > 0 then "warning" else nil }
				else { text = msg.error or "That did not work.", tone = "danger" }
			if msg.ok then
				state.review = nil
				state.views.review = nil
				return state, { { to = "provider:notes", msg = { unwatch = "review" } } }
			end
		end
	end,

	view = function(state: State, app: any)
		local lint: any = state.views.lint or {}
		local acp_run = state.run and find_run(app, state.run.acp)
		local log = state.views.entries or {}
		local entries: { Element } = {}
		for index, entry in log do
			if index > 6 then
				break
			end
			table.insert(entries, ui.row {
				gap = "small",
				ui.text { string.sub(entry.day, 6), class = "muted small", style = { width = 40 } },
				ui.text { entry.op, class = "small wiki-op", style = { width = 46 } },
				ui.row { grow = true, gap = "none", ui.text { entry.title, class = "small", truncate = true } },
			})
		end
		local dangling: { Element } = {}
		for _, link in lint.unresolved or {} do
			if #dangling >= 12 then
				break
			end
			table.insert(dangling, ui.row {
				class = "ref",
				align = "center",
				msg = { create = link.target },
				ui.row { grow = true, gap = "none", ui.text { link.target, class = "ref-title", truncate = true } },
				ui.text { `{link.count}×`, class = "muted small" },
			})
		end
		local stale_days = lint.stale_days or 90
		return ui.column {
			class = "card",
			grow = true,
			gap = "none",
			ui.row {
				class = "card-head",
				align = "center",
				ui.icon { "book-open" },
				ui.row { grow = true, gap = "none", ui.text { "Wiki", class = "card-title" } },
				state.run and ui.icon { "loader-circle", spin = true, size = "small", tooltip = `{OPS[state.run.op].label}: {state.run.title}` },
			},
			ui.column {
				grow = true,
				scroll = true,
				padding = "large",
				gap = "large",
				actions(state, (state.views.raw or {}).rows or {}),
				state.notice and ui.text { state.notice.text, tone = (state.notice.tone or "muted") :: any, size = "small", wrap = true },
				state.run and ui.column {
					gap = "small",
					ui.row {
						align = "center",
						ui.text { `{OPS[state.run.op].label}: {state.run.title}`, class = "small", weight = "medium", truncate = true },
						ui.spacer(),
						state.run.acp and icon_button { icon = "square", tooltip = "Stop the agent", size = "small", msg = "stop" },
					},
					acp_run and (if acp_run.question then agent_run { run = acp_run, lines = 0, tools = 4 } else run_line(acp_run)),
				},
				answer_card(state),
				section("Runs", "The agent has not run yet.", runs_list(state)),
				section("Links to pages that don't exist", "None.", dangling),
				section("Wiki pages nothing links to", "None.", page_rows(lint.orphans, 12)),
				section("Wiki pages with no raw/ source", "None.", page_rows(lint.unsourced, 12)),
				section(`Not checked in {stale_days} days`, "None.", page_rows(lint.stale, 12)),
				section("log.md", "Nothing logged yet.", entries),
			},
			review_dialog(state),
		}
	end,
}
