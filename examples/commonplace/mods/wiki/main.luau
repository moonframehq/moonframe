-- The wiki panel (the Workspace layout's right pane): Karpathy's loop over
-- the vault. Ingest a raw/ source, Ask with "file back", and Lint, each run
-- by a coding agent through the built-in `acp` provider in the vault's
-- folder and kept to wiki/ and index.md (providers/acp `within`). The notes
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

type Run = { wiki: string, acp: string?, op: string, title: string, question: string?, drafts: string? }

type State = {
	views: { [string]: any },
	question: string,
	-- The source picker under Ingest is open.
	picking: boolean,
	-- The run going, from `begin` to `finish`.
	run: Run?,
	-- A question's answer, to read and file back.
	answer: { question: string, text: string }?,
	-- The run shown in the review dialog.
	review: string?,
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


This run answers the user's question, which follows. Read index.md first, then the wiki pages it points to, then the raw/ sources to check them. Write nothing: this run only answers. Cite each claim with a [[wiki page]] or a [[raw/source]] link. The user may file the answer back into the wiki.]==]

local LINT = [==[


This run lints the wiki. The engine already found the mechanical problems, in the context as `findings`: `orphans` (wiki pages nothing links to), `unresolved` (links to pages that don't exist), `unsourced` (wiki pages linking no raw/ source), `stale` (pages whose `checked:` date is missing or older than `stale_days`). Fix what you can in wiki/: link orphans from related pages, create pages for concepts that are linked but missing, add the missing source links, check stale pages against their sources and update `checked:`. Then look for what only reading finds: contradictions between pages, and claims a newer source overturns. Propose fixes to pages outside wiki/. End with a short report of what you found and changed.]==]

local OPS = {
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
		table.insert(sends, { to = "provider:notes", msg = { watch = { id = "review", kind = "wiki-run", run = state.review } } })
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
		if line.tag == "skip" then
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
	local context: { [string]: any } = { today = state.today, drafts = run.drafts }
	local instructions = COMMON
	local words = run.title
	if run.op == "ingest" then
		instructions ..= INGEST
		context.source = run.title
		words = `Ingest {run.title}`
	elseif run.op == "query" then
		instructions ..= ASK
		words = run.question or run.title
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

local function open_review(state: State, id: string)
	state.review = id
	state.views.review = nil
	return state, { { to = "provider:notes", msg = { watch = { id = "review", kind = "wiki-run", run = id }, again = true } } }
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

local function runs_list(state: State): { Element }
	local rows: { Element } = {}
	for index, run in (state.views.runs or {}).rows or {} do
		if index > 6 then
			break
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
		},
		ui.input {
			id = "wiki-ask",
			value = state.question,
			placeholder = if busy then "The agent is working…" else "Ask the wiki…",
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
		chat_markdown { text = wikify(answer.text), link = "link" },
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
		table.insert(body, diff_view { path = page.path, status = CHANGE[page.change] or "M", hunks = hunks(page.diff or {}) })
	end
	if #(run.proposals or {}) > 0 then
		table.insert(body, ui.text { "Proposed changes to your pages", class = "section-label" })
		for _, proposal in run.proposals do
			local status = if proposal.applied then "applied" elseif run.status == "review" then "waiting for you" else "not applied"
			table.insert(body, ui.text { `{proposal.path} · {status}`, size = "small", tone = "muted" })
			table.insert(body, diff_view { path = proposal.path, status = if proposal.new then "A" else "M", hunks = hunks(proposal.diff or {}) })
		end
	end
	if run.missing then
		table.insert(body, ui.text { "This run is no longer kept.", class = "muted small" })
	elseif not run.id then
		table.insert(body, ui.text { "Loading…", class = "muted small" })
	end
	local buttons: { any } = { { label = "Close", msg = "close-review", variant = "ghost" } }
	if run.status == "review" then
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
		-- A run the app quit during is over: the provider marks it so at
		-- the next begin, and what it wrote is reviewed as made elsewhere.
		state.run = nil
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
		elseif msg == "close-review" then
			state.review = nil
			state.views.review = nil
			return state, { { to = "provider:notes", msg = { unwatch = "review" } } }
		elseif msg == "stop" and state.run and state.run.acp then
			return state, { { to = "provider:acp", msg = { cancel = state.run.acp } } }
		end
		if type(msg) ~= "table" then
			return
		end
		if msg.view then
			state.views[msg.view] = msg.data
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
			return begin(state, "query", words, { question = words })
		elseif msg.ingest and not state.run then
			return begin(state, "ingest", msg.ingest, {})
		elseif msg.review then
			return open_review(state, msg.review)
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
			state.run = nil
			if not msg.ok then
				state.notice = { text = msg.error or "The run could not be recorded.", tone = "danger" }
			elseif msg.record and msg.record.status == "review" then
				return open_review(state, msg.record.id)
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
		local log = log_entries((state.views.log or {}).text or "")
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
					acp_run and agent_run { run = acp_run, lines = 0, tools = 4 },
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
