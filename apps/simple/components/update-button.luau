-- A newer Simple, offered beside the bar's other buttons: "Update" opens
-- the release's notes and installs it, and the same button then counts the
-- download. Mounted all the time, in either of Simple's bars: the app shows
-- its own pill where this isn't. Once the newer Simple runs, "What's new" opens
-- a chat that tells what changed.

local progress = use "progress"
local whats_new = use "whats-new"

type Going = {
	step: "offered" | "downloading" | "installing",
	version: string,
	current: string?,
	page: string,
	installs: boolean,
	notes: { string },
	percent: number?,
}
type News = { step: "updated", version: string, page: string, since: string, repo: string, tags: { string } }
type Update = Going | News
type Props = { id: string?, update: Update? }
type State = { open: boolean }

-- Notes listed; the release's page has the others.
local SHOWN = 5
local WIDTH = 340
-- What the popover leaves inside its own padding and border.
local INNER = WIDTH - 34

-- How high the window has to be for the card, each note at its longest: Simple
-- may be a launcher, only as high as its field. While downloading too, as
-- cancelling brings the notes back into the open card.
local BARE, NOTE = 260, 80

local function room(update: Going): Send
	local listed = math.min(#update.notes, SHOWN)
	return { to = "app:grow", msg = { width = 680, height = BARE + NOTE * listed } }
end

-- The shell gives back the room the card took.
local function close(state: State): { any }?
	if not state.open then
		return nil
	end
	state.open = false
	return { { to = "parent", msg = "tools-closed" } }
end

local function face(update: Going): (string, string, string)
	if update.step == "downloading" then
		return "arrow-down", if update.percent then `{update.percent}%` else "Downloading", "How the update is going"
	elseif update.step == "installing" then
		return "rotate-cw", "Restarting", "The update is in: Simple starts again"
	end
	return "arrow-down", "Update", `Simple {update.version} is available`
end

local function heading(title: string, detail: string?): Element
	return ui.row {
		align = "center",
		ui.text { title, weight = "semibold" },
		ui.spacer(),
		detail and ui.text { detail, size = "small", tone = "muted" },
	}
end

local function offered(update: Going): { any }
	local rows: { any } = {}
	for index = 1, math.min(#update.notes, SHOWN) do
		table.insert(rows, ui.row {
			class = "update-note",
			align = "start",
			ui.row { class = "update-note-dot", width = 5, height = 5, shrink = false },
			ui.column { grow = true, ui.text { update.notes[index], size = "small", wrap = true } },
		})
	end
	local more = #update.notes - #rows
	return {
		heading(`New in {update.version}`, update.current and `You have {update.current}`),
		#rows > 0 and ui.column { class = "update-notes", table.unpack(rows) },
		ui.row {
			ui.row {
				class = "update-link",
				msg = "page",
				ui.text { if more > 0 then `And {more} more` else "Release notes", size = "small" },
				ui.icon { name = "arrow-up-right", size = 12 },
			},
		},
		ui.row {
			gap = "small",
			align = "center",
			ui.button { if update.installs then "Update and restart" else "Download", variant = "primary", small = true, msg = "install" },
			ui.button { "Later", variant = "ghost", small = true, msg = "later" },
		},
		update.installs and ui.text { "Chats keep working while Simple restarts.", size = "small", tone = "muted", wrap = true },
	}
end

-- Two buttons in one pill: ask, or put it away.
local function news(update: News): Element
	return ui.row {
		class = { "update-button", "update-news" },
		height = 24,
		shrink = false,
		align = "center",
		ui.row {
			class = "update-news-ask",
			height = 24,
			align = "center",
			tooltip = `Simple is now {update.version}: ask what changed since {update.since}`,
			msg = "ask",
			ui.icon { name = "sparkles", size = 13 },
			ui.text { "What's new", size = "small", weight = "medium" },
		},
		ui.row {
			class = "update-news-close",
			height = 24,
			align = "center",
			tooltip = "Dismiss",
			accessibility_label = "Dismiss",
			msg = "seen",
			ui.icon { name = "close", size = 11 },
		},
	}
end

local function going(update: Going): { any }
	local loading = update.step == "downloading"
	return {
		heading(if loading then `Downloading {update.version}` else `Installing {update.version}`, if loading and update.percent then `{update.percent}%` else nil),
		progress {
			value = if loading and update.percent then update.percent / 100 else nil,
			busy = not (loading and update.percent),
			percent = false,
			width = INNER,
			height = 6,
			class = "update-progress",
		},
		ui.text { "Simple restarts when it is ready. Chats keep working.", size = "small", tone = "muted", wrap = true },
		loading and ui.row { ui.button { "Cancel", variant = "outline", small = true, msg = "cancel" } },
	}
end

return component {
	title = "Update Button",
	category = "Simple",
	icon = "sparkles",
	description = "A newer Simple in the title bar: what is new, installing it, how the download is going, and once it runs, a chat about what changed.",
	when = "Simple's shell only: mounted all the time, it draws the update in place of the app's own pill.",
	props = {
		["update"] = "`app.update`; nothing shows without one",
	},
	styles = {
		[".update-button"] = { padding = { 0, 10 }, radius = 999, gap = 6, background = "accent/15", color = "accent" },
		[".update-button:hover"] = { background = "accent/25" },
		[".update-button:selected"] = { background = "accent/25" },
		[".update-news"] = { padding = 0, gap = 0 },
		[".update-news-ask"] = { padding = { 0, 4, 0, 10 }, gap = 6 },
		[".update-news-close"] = { padding = { 0, 8, 0, 4 }, color = "accent/60" },
		[".update-news-close:hover"] = { color = "accent" },
		[".update-card"] = { gap = 12 },
		[".update-notes"] = { gap = 8 },
		[".update-note"] = { gap = 10 },
		-- In the middle of its first line.
		[".update-note-dot"] = { radius = 999, background = "accent", margin = { 7, 0, 0, 0 } },
		[".update-link"] = { gap = 3, color = "accent" },
		[".update-progress"] = { background = "accent/18", color = "accent", radius = 999 },
	},
	example = {
		id = "example",
		update = {
			step = "offered",
			version = "1.12.0",
			current = "1.11.0",
			page = "https://example.com",
			installs = true,
			notes = { "A live map of what takes the space on your disk", "Agents get an SSH key of their own when one asks" },
		},
	},

	init = function(previous: State?, _props: any, restored: boolean): (State, { any })
		-- Asked again each time it loads: the app forgets with a reload.
		return if previous and not restored then previous else { open = false }, { { to = "app:update", msg = "draw" } }
	end,

	update = function(state: State, msg: any, props: Props): (State?, { any }?)
		if msg == "toggle" then
			if state.open or not props.update or props.update.step == "updated" then
				return state, close(state)
			end
			state.open = true
			return state, { { to = "parent", msg = "tools-open" }, room(props.update) }
		elseif msg == "close" or msg == "ended" then
			-- "ended" is the app's: nothing is offered any more.
			return state, close(state)
		elseif msg == "page" and props.update then
			return state, { { to = "app:open", msg = props.update.page } }
		elseif msg == "install" then
			-- Stays open: it goes on as the download's.
			return state, { { to = "app:update", msg = "install" } }
		elseif msg == "later" then
			local sends = close(state) or {}
			table.insert(sends, { to = "app:update", msg = "later" })
			return state, sends
		elseif msg == "ask" and props.update and props.update.step == "updated" then
			local asked: any = whats_new { update = props.update }
			-- The shell says "seen" once the chat started: until then it can be asked again.
			return state, { { to = "parent", msg = { start_from = asked.text, aside = asked.aside } } }
		elseif msg == "seen" then
			return state, { { to = "app:update", msg = "seen" } }
		elseif msg == "cancel" then
			return state, { { to = "app:update", msg = "cancel" } }
		end
		return nil, nil
	end,

	leave = close,

	build = function(props: Props, state: State)
		local update = props.update
		if not update then
			return ui.row { float = "top-left", width = 0, shrink = false }
		end
		if update.step == "updated" then
			return news(update)
		end
		local icon, label, tooltip = face(update)
		return ui.popover {
			open = state.open,
			dismiss = "close",
			side = "bottom",
			align = "end",
			gap = 6,
			width = WIDTH,
			keys = { escape = "close" },
			content = ui.column { class = "update-card", table.unpack(if update.step == "offered" then offered(update) else going(update)) },
			ui.row {
				class = "update-button",
				height = 24,
				shrink = false,
				align = "center",
				selected = state.open,
				tooltip = tooltip,
				msg = "toggle",
				ui.icon { name = icon :: any, size = 13 },
				ui.text { label, size = "small", weight = "medium" },
			},
		}
	end,
}
