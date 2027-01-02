-- Studio: pure-Luau multi-surface creative workspace plugin for Simple.
-- Demonstrates `navigation = "own"`, `topbar = "own"`, named personas
-- (`tab.props.agents`), live `pin` context chips (`simple/app-chat`),
-- editorial `clip-editor` (`review = true`), and shared structured records
-- (`provider:collections`).

local studio_film = use "studio-film"
local studio_nav = use "studio-nav"
local studio_tabs = use "studio-tabs"

type WorkspaceTab = { id: string, title: string, icon: string?, closable: boolean? }
type RecordSummary = {
	id: string,
	kind: string,
	parent: string?,
	title: string,
	status: string?,
	tags: { string }?,
	data: { [string]: any }?,
}

type State = {
	section: string,
	project: string?,
	subview: string,
	tabs: { WorkspaceTab },
	active_tab: string,
	next_tab: number,
	video_path: string?,
	compare_path: string?,
	compare_label: string?,
	adding_project: boolean,
	project_draft: string,
	beat_title: string,
	beat_from: string,
	-- Ephemeral runtime coordination synced from Simple & provider:collections.
	records: { RecordSummary },
	heard_chat: number,
	chat_open: boolean,
	active_agent: string?,
	pinned_label: string?,
	shared_chats: { [string]: boolean },
	error: string?,
	ui_seq: number,
	next_id: number,
}

local AGENTS = {
	{
		id = "director",
		name = "Director",
		icon = "clapperboard",
		about = "Visual storytelling and editorial judgment",
		brief = "You are Director, an editorial and visual storytelling collaborator for this Studio workspace. Review the pinned cut moments, beats, and notes the user shares. When the user shares Studio records with this chat, you can read and update them in the `studio` collection namespace.",
		starters = {
			"Work through the story arc",
			"Keep the idea, sharpen the frame",
			"Plan a different take for this beat",
		},
	},
	{
		id = "editor",
		name = "Editor",
		icon = "scissors",
		about = "Pacing, cuts, rhythm, and shot assembly",
		brief = "You are Editor, focused on shot assembly, pacing, beat markers, and cut comparisons for this Studio workspace. When the user shares Studio records with this chat, you can read and update them in the `studio` collection namespace.",
		starters = {
			"Review the beat transitions",
			"Compare this cut with the previous version",
			"List open review comments to address",
		},
	},
}

local DEFAULT_TABS: { WorkspaceTab } = {
	{ id = "studio", title = "Studio", icon = "layout-grid" },
	{ id = "film", title = "Film Workshop", icon = "film", closable = true },
}

local function base_name(path: string): string
	return string.match(path, "([^/\\]+)$") or path
end

local function clamp_text(text: string, limit: number): string
	local clean = (string.gsub(text, "[%c]", " "))
	local len = utf8.len(clean)
	if len and len > limit then
		local stop = utf8.offset(clean, limit)
		if stop then
			return string.sub(clean, 1, stop - 1) .. "…"
		end
	end
	return clean
end

local function sanitize_label(text: string): string
	return clamp_text(text, 80)
end

local function sanitize_pin_text(text: string): string
	return clamp_text(text, 500)
end

local function agent_name(id: string?): string
	for _, agent in AGENTS do
		if agent.id == id then
			return agent.name
		end
	end
	return "Director"
end

local function publish_ui(state: State, extra: { [string]: any }?): any
	state.ui_seq += 1
	local payload: { [string]: any } = {
		seq = state.ui_seq,
		section = state.section,
		project = state.project,
		tabs = state.tabs,
		active_tab = state.active_tab,
		next_tab = state.next_tab,
	}
	if extra then
		for k, v in extra do
			payload[k] = v
		end
	end
	return { to = "topic:studio/ui", msg = payload }
end

local function app_chat_ask(state: State, props: any, fields: { [string]: any }): any?
	local key = props and props.chat_key
	if type(key) ~= "string" or key == "" then
		return nil
	end
	local payload: { [string]: any } = {
		n = state.heard_chat + 1,
		app = "studio",
		key = key,
	}
	for k, v in fields do
		payload[k] = v
	end
	return { to = "topic:simple/app-chat", msg = payload }
end

local function filter_records(records: { RecordSummary }, kind: string): { RecordSummary }
	local out: { RecordSummary } = {}
	for _, rec in records do
		if rec.kind == kind then
			table.insert(out, rec)
		end
	end
	return out
end

local function overview_surface(state: State, projects: { RecordSummary }, beats: { RecordSummary }, comments: { RecordSummary })
	local cards: { any } = {}
	for _, proj in projects do
		table.insert(cards, ui.row {
			align = "center",
			gap = "small",
			padding = "normal",
			msg = { open_project = proj.id },
			style = { background = "card", radius = 8, border = "all" },
			ui.icon { "folder", tone = "accent" },
			ui.column {
				grow = true,
				gap = "none",
				ui.text { proj.title, weight = "semibold", truncate = true },
				ui.text { proj.status or "Active project", size = "small", tone = "muted" },
			},
			ui.button { "Open workshop", small = true, variant = "outline", msg = { open_project = proj.id } },
		})
	end
	return ui.column {
		grow = true,
		gap = "normal",
		padding = "large",
		scroll = "y",
		ui.row {
			align = "center",
			gap = "small",
			shrink = false,
			ui.column {
				grow = true,
				gap = "none",
				ui.text {
					if state.section == "artifacts" then "Artifacts" else "Studio Workspace",
					size = "large",
					weight = "semibold",
				},
				ui.text {
					"Projects, beats, and review comments stay in sync across navigation, tabs, workshops, and Studio agents via collections.",
					size = "small",
					tone = "muted",
					wrap = true,
				},
			},
			ui.button { "Open Film Workshop", icon = "film", variant = "primary", msg = { tab_pick = "film" } },
		},
		ui.row {
			gap = "normal",
			shrink = false,
			ui.column {
				grow = true,
				padding = "normal",
				gap = "none",
				style = { background = "card", radius = 8, border = "all" },
				ui.text { tostring(#projects), size = "large", weight = "semibold" },
				ui.text { "Projects", size = "small", tone = "muted" },
			},
			ui.column {
				grow = true,
				padding = "normal",
				gap = "none",
				style = { background = "card", radius = 8, border = "all" },
				ui.text { tostring(#beats), size = "large", weight = "semibold" },
				ui.text { "Beats", size = "small", tone = "muted" },
			},
			ui.column {
				grow = true,
				padding = "normal",
				gap = "none",
				style = { background = "card", radius = 8, border = "all" },
				ui.text { tostring(#comments), size = "large", weight = "semibold" },
				ui.text { "Review notes", size = "small", tone = "muted" },
			},
		},
		if #cards > 0 then ui.column { gap = "small", table.unpack(cards) } else ui.column {
			padding = "normal",
			gap = "small",
			style = { background = "card", radius = 8, border = "all" },
			ui.text { "No projects saved yet", weight = "medium" },
			ui.text {
				"Use the + button under Projects in the left navigation, or jump straight into the Film Workshop.",
				size = "small",
				tone = "muted",
				wrap = true,
			},
		},
	}
end

return mod<<State>> {
	region = "activity",
	saved = false,
	subscribe = { "studio/ui", "simple/app-chat-shown" },
	tab = {
		title = "Studio",
		icon = "clapperboard",
		props = {
			navigation = "own",
			navigation_width = 232,
			topbar = "own",
			agents = AGENTS,
		},
	},

	init = function(_, props: any): (State, { any })
		local state: State = {
			section = "workshops",
			project = nil,
			subview = "watch",
			tabs = table.clone(DEFAULT_TABS),
			active_tab = "film",
			next_tab = 2,
			video_path = nil,
			compare_path = nil,
			compare_label = nil,
			adding_project = false,
			project_draft = "",
			beat_title = "",
			beat_from = "",
			records = {},
			heard_chat = 0,
			chat_open = false,
			active_agent = nil,
			pinned_label = nil,
			shared_chats = {},
			ui_seq = 0,
			next_id = 1,
		}
		if props and (props.shown or props.navigation) then
			return state, { { to = "provider:collections", msg = { watch = true } } }
		end
		return state, {}
	end,

	update = function(state: State, msg: any, props: any): ...any
		local event = if type(msg) == "table" then msg else {}
		local what = event.msg or msg
		local sends: { any } = {}

		-- 1. Live collections push from `provider:collections`.
		if type(event.collections) == "table" then
			if type(event.collections.error) == "string" then
				state.error = event.collections.error
			elseif type(event.collections.granted) == "string" and type(event.collections.chat) == "string" then
				state.shared_chats[event.collections.chat] = true
				state.error = nil
			elseif type(event.collections.items) == "table" then
				state.records = event.collections.items
				state.error = nil
			end
			return state
		end

		-- 2. Simple `app-chat` status topic (`simple/app-chat-shown`).
		if event.topic == "simple/app-chat-shown" and type(event.value) == "table" then
			local value = event.value
			if type(value.heard) == "number" then
				state.heard_chat = value.heard
			end
			if value.app == "studio" then
				state.chat_open = value.show == "side" or value.show == "full"
				state.active_agent = if type(value.agent) == "string" then value.agent else nil
				if value.pin == false then
					state.pinned_label = nil
				end
			end
			return state
		end

		-- 3. Intra-plugin navigation/tab sync (`studio/ui`).
		if event.topic == "studio/ui" and type(event.value) == "table" then
			local value = event.value
			if type(value.seq) == "number" and value.seq > state.ui_seq then
				state.ui_seq = value.seq
			end
			if type(value.section) == "string" then state.section = value.section end
			state.project = if type(value.project) == "string" then value.project else nil
			if type(value.tabs) == "table" then state.tabs = value.tabs end
			if type(value.active_tab) == "string" then state.active_tab = value.active_tab end
			if type(value.next_tab) == "number" then state.next_tab = value.next_tab end
			if props and props.shown and type(value.open_agent) == "string" then
				local ask = app_chat_ask(state, props, { show = "side", agent = value.open_agent })
				if ask then table.insert(sends, ask) end
			end
			return state, sends
		end

		-- 4. Navigation actions (`studio#navigation`).
		if what == "back_to_chats" then
			return state, { { to = "topic:simple/go", msg = { chats = true } } }
		elseif event.nav_section then
			state.section = event.nav_section
			state.project = nil
			state.active_tab = if event.nav_section == "workshops" then "film" else "studio"
			return state, { publish_ui(state) }
		elseif event.nav_project then
			state.project = event.nav_project
			state.section = "workshops"
			state.active_tab = "film"
			return state, { publish_ui(state) }
		elseif event.nav_agent then
			return state, { publish_ui(state, { open_agent = event.nav_agent }) }
		elseif what == "toggle_add_project" then
			state.adding_project = not state.adding_project
			state.project_draft = ""
			return state
		elseif what == "project_draft" then
			state.project_draft = event.value or ""
			return state
		elseif what == "create_project" then
			local title = string.match(state.project_draft, "^%s*(.-)%s*$") or ""
			if title == "" then return state end
			state.adding_project = false
			state.project_draft = ""
			return state, {
				{ to = "provider:collections", msg = { put = { kind = "project", title = title, status = "active", data = { icon = "film" } } } },
			}
		end

		-- 5. Topbar workspace tab actions (`studio#topbar` & `studio#shown`).
		if event.tab_pick then
			state.active_tab = event.tab_pick
			if event.tab_pick == "film" then state.section = "workshops" end
			return state, { publish_ui(state) }
		elseif event.tab_close then
			local kept: { WorkspaceTab } = {}
			for _, tab in state.tabs do
				if tab.id ~= event.tab_close then
					table.insert(kept, tab)
				end
			end
			if #kept == 0 then kept = table.clone(DEFAULT_TABS) end
			state.tabs = kept
			if state.active_tab == event.tab_close then
				state.active_tab = kept[1].id
			end
			return state, { publish_ui(state) }
		elseif what == "tab_new" then
			state.next_tab += 1
			local id = `workshop-{state.next_tab}`
			local tabs = table.clone(state.tabs)
			table.insert(tabs, { id = id, title = `Cut {state.next_tab}`, icon = "film", closable = true })
			state.tabs = tabs
			state.active_tab = id
			return state, { publish_ui(state) }
		elseif event.open_project then
			state.project = event.open_project
			state.active_tab = "film"
			return state, { publish_ui(state) }
		end

		-- 6. Film workshop actions (`studio#shown`).
		if event.subview then
			state.subview = event.subview
			return state
		elseif event.open_agent then
			local ask = app_chat_ask(state, props, { show = "side", agent = event.open_agent })
			if ask then table.insert(sends, ask) end
			return state, sends
		elseif what == "pick_video" or what == "pick_compare" then
			return state, {
				{
					to = "app:pick",
					msg = {
						kind = "open",
						prompt = if what == "pick_compare" then "Choose comparison cut" else "Choose video cut",
						types = { "mp4", "mov", "m4v", "mkv", "webm" },
						reply = { picked = what },
					},
				},
			}
		elseif event.picked == "pick_video" or event.picked == "pick_compare" then
			if event.cancelled then return state end
			local path = event.paths and event.paths[1]
			if type(path) ~= "string" or path == "" then return state end
			if event.picked == "pick_compare" then
				state.compare_path = path
				state.compare_label = base_name(path)
			else
				state.video_path = path
			end
			return state
		elseif what == "beat_title" then
			state.beat_title = event.value or ""
			return state
		elseif what == "beat_from" then
			state.beat_from = event.value or ""
			return state
		elseif what == "add_beat" then
			local title = string.match(state.beat_title, "^%s*(.-)%s*$") or ""
			if title == "" then return state end
			local from = math.max(0, tonumber(state.beat_from) or 0)
			state.beat_title = ""
			state.beat_from = ""
			return state, {
				{
					to = "provider:collections",
					msg = {
						put = {
							kind = "beat",
							parent = state.project or "film",
							title = title,
							data = { from = from },
						},
					},
				},
			}
		elseif event.delete_record then
			return state, { { to = "provider:collections", msg = { delete = event.delete_record } } }
		elseif event.toggle_comment then
			return state, {
				{ to = "provider:collections", msg = { patch = { id = event.toggle_comment, status = event.status } } },
			}
		elseif what == "moment" then
			local tc = event.timecode or "0:00"
			local frame = if type(event.frame) == "number" then ` · Frame {event.frame}` else ""
			local marker_raw = if type(event.marker) == "table" and type(event.marker.label) == "string"
				then event.marker.label
				elseif type(event.marker) == "string" then event.marker
				else ""
			local marker = if marker_raw ~= "" then ` · {marker_raw}` else ""
			local label = sanitize_label(`Film · {tc}{marker}`)
			state.pinned_label = label
			local ask = app_chat_ask(state, props, {
				pin = {
					id = "studio-moment",
					icon = "film",
					label = label,
					text = sanitize_pin_text(`Reviewing Film at {tc}{frame}{marker}.`),
				},
			})
			if ask then table.insert(sends, ask) end
			return state, sends
		elseif what == "comment" then
			local note_text = if type(event.note) == "string" and event.note ~= "" then event.note else "Frame review note"
			local tc = event.timecode or "0:00"
			state.next_id += 1
			table.insert(sends, {
				to = "provider:collections",
				msg = {
					put = {
						kind = "comment",
						parent = state.project or "film",
						title = note_text,
						status = "open",
						data = { at = event.at or 0, frame = event.frame, timecode = tc },
					},
				},
			})
			local label = sanitize_label(`Note · {tc}`)
			state.pinned_label = label
			local ask = app_chat_ask(state, props, {
				show = "side",
				agent = "director",
				pin = {
					id = `studio-comment-{state.next_id}`,
					icon = "message-circle",
					label = label,
					text = sanitize_pin_text(`Review note at {tc}: {note_text}`),
				},
			})
			if ask then table.insert(sends, ask) end
			return state, sends
		elseif event.pin_beat then
			local beat = event.pin_beat
			local label = sanitize_label(`Beat · {beat.title}`)
			state.pinned_label = label
			local ask = app_chat_ask(state, props, {
				show = "side",
				agent = "director",
				pin = {
					id = `studio-beat-{beat.id}`,
					icon = "bookmark",
					label = label,
					text = sanitize_pin_text(`Focus on beat "{beat.title}" starting at {beat.from}s.`),
				},
			})
			if ask then table.insert(sends, ask) end
			return state, sends
		elseif type(event.share_records) == "string" and event.share_records ~= "" then
			return state, { { to = "provider:collections", msg = { grant = { chat = event.share_records } } } }
		elseif type(event.unshare_records) == "string" and event.unshare_records ~= "" then
			state.shared_chats[event.unshare_records] = nil
			return state, { { to = "provider:collections", msg = { revoke = event.unshare_records } } }
		elseif event.pin_comment then
			local note = event.pin_comment
			local tc = note.timecode or "0:00"
			local label = sanitize_label(`Note · {tc}`)
			state.pinned_label = label
			local ask = app_chat_ask(state, props, {
				show = "side",
				agent = "director",
				pin = {
					id = `studio-note-{note.id}`,
					icon = "message-circle",
					label = label,
					text = sanitize_pin_text(`Editorial review note at {tc}: {note.title}`),
				},
			})
			if ask then table.insert(sends, ask) end
			return state, sends
		end

		return state
	end,

	view = function(state: State, app, props: any)
		if props and props.topbar then
			return studio_tabs { tabs = state.tabs, active = state.active_tab }
		end
		local projects_raw = filter_records(state.records, "project")
		if props and props.navigation then
			local nav_projects = {}
			for _, rec in projects_raw do
				table.insert(nav_projects, { id = rec.id, title = rec.title, icon = rec.data and rec.data.icon or "folder" })
			end
			return studio_nav {
				section = state.section,
				project = state.project,
				active_agent = state.active_agent,
				projects = nav_projects,
				agents = AGENTS,
				adding_project = state.adding_project,
				project_draft = state.project_draft,
			}
		end
		if not (props and props.shown) then
			return ui.icon "clapperboard"
		end

		local beats_raw = filter_records(state.records, "beat")
		local comments_raw = filter_records(state.records, "comment")
		if state.active_tab == "studio" then
			return overview_surface(state, projects_raw, beats_raw, comments_raw)
		end

		local beats = {}
		for _, rec in beats_raw do
			if state.project and rec.parent ~= state.project then
				continue
			end
			local from = (rec.data and tonumber(rec.data.from)) or 0
			local to = rec.data and tonumber(rec.data.to)
			table.insert(beats, { id = rec.id, title = rec.title, from = from, to = to })
		end
		local comments = {}
		for _, rec in comments_raw do
			if state.project and rec.parent ~= state.project then
				continue
			end
			table.insert(comments, {
				id = rec.id,
				title = rec.title,
				status = rec.status,
				at = rec.data and tonumber(rec.data.at),
				timecode = rec.data and rec.data.timecode,
				frame = rec.data and tonumber(rec.data.frame),
			})
		end
		local film_title = "Film Workshop"
		if state.project then
			for _, rec in projects_raw do
				if rec.id == state.project then
					film_title = rec.title
					break
				end
			end
		end
		local cut_label = if state.video_path then base_name(state.video_path) else "No cut loaded"
		local chat_window = if props and type(props.chat_window) == "string" then props.chat_window else nil
		return studio_film {
			film_title = film_title,
			cut_label = cut_label,
			subview = state.subview,
			video_path = state.video_path,
			compare_path = state.compare_path,
			compare_label = state.compare_label,
			beats = beats,
			comments = comments,
			beat_title = state.beat_title,
			beat_from = state.beat_from,
			media = app.media,
			pinned_label = state.pinned_label,
			chat_open = state.chat_open,
			active_agent_name = agent_name(state.active_agent),
			chat_window = chat_window,
			records_shared = if chat_window then state.shared_chats[chat_window] == true else false,
			error = state.error,
		}
	end,
}
