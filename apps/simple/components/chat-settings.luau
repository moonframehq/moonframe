-- What Settings says of chats: how long they are kept, whether the examples
-- show, and whether a window that breaks is repaired.
--
-- A limit deletes chats, so what could delete any is only tried first: the
-- chat provider says how many would go, and nothing changes until the user
-- confirms. What can only keep more is done at once.

type Keep = { days: number, favorites: boolean, filed: boolean }
type State = {
	-- The list of limits is open.
	picking: boolean,
	-- What waits for the user, and how many chats it would delete once known.
	wanted: Keep?,
	count: number?,
	-- Numbers what is tried, so an older answer is not taken for this one's.
	tried: number,
	problem: string?,
}
type Quick = { available: boolean, on: boolean, keys: string?, taken: boolean, recording: boolean }
type Props = { id: string?, quick: Quick?, problem: string?, keep: any, examples: any, mends: boolean? }

local LIMITS = {
	{ id = "0", label = "Never" },
	{ id = "30", label = "After 30 days" },
	{ id = "90", label = "After 90 days" },
	{ id = "365", label = "After a year" },
}

local function keep_of(props: Props): Keep
	local keep = props.keep or {}
	return { days = keep.days or 0, favorites = keep.favorites ~= false, filed = keep.filed ~= false }
end

local function ask(msg: any): { any }
	return { { to = "provider:chat", msg = msg } }
end

local function plural(count: number): string
	return if count == 1 then "1 chat" else `{count} chats`
end

local function age(days: number): string
	return if days == 365 then "a year" else `{days} days`
end

-- Whether going from `now` to `new` can delete a chat `now` keeps.
local function stricter(now: Keep, new: Keep): boolean
	if new.days == 0 then
		return false
	end
	return now.days == 0 or new.days < now.days or (now.favorites and not new.favorites) or (now.filed and not new.filed)
end

local function set(state: State, props: Props, field: string, value: any): { any }
	local now = keep_of(props)
	local new: any = table.clone(state.wanted or now)
	new[field] = value
	state.wanted, state.count = nil, nil
	-- An answer on its way is about something else now.
	state.tried += 1
	if new.days == now.days and new.favorites == now.favorites and new.filed == now.filed then
		return {}
	elseif not stricter(now, new) then
		return ask { keep_chats = new, confirm = true, id = "settings:set" }
	end
	state.wanted = new
	return ask { keep_chats = new, id = `settings:try:{state.tried}` }
end

return component<<Props>> {
	title = "Chat Settings",
	category = "Simple",
	icon = "settings",
	description = "How long Simple keeps chats, which it keeps whatever their age, whether examples show, and whether a window that breaks is repaired. A limit says how many chats it would delete before it is set.",
	when = "Simple's page of Settings only (mods/settings-chats): the chat provider takes these changes from that mod alone. It hears `look` as the page shows, and `{ agreed = { days?, favorites?, filed? } }`.",
	props = {
		["quick"] = "Menu bar and new chat shortcut controls on macOS",
		["problem"] = "An error changing a quick chat setting",
		["keep"] = "`app.chat.history.keep`: { days, favorites, filed }",
		["examples"] = "`app.chat.examples`",
		["mends"] = "`app.chat.mends`",
	},
	styles = {
		[".settings-warning"] = { padding = 12, gap = 8, radius = 10, background = "warning/12", margin = { 12, 0, 0, 0 } },
	},
	example = { id = "example", keep = { days = 0, favorites = true, filed = true } },

	init = function(previous: any)
		return { picking = false, wanted = nil, count = nil, tried = (previous and previous.tried) or 0, problem = nil } :: State
	end,

	update = function(state: State, msg: any, props: Props)
		if msg == "look" then
			-- What waited since the page last showed may be about more chats now,
			-- so there is nothing to confirm until they are counted again.
			if state.wanted then
				state.count = nil
				state.tried += 1
				return state, ask { keep_chats = state.wanted, id = `settings:try:{state.tried}` }
			end
		elseif msg == "limits" then
			state.picking = not state.picking
		elseif msg == "limits-away" then
			state.picking = false
		elseif msg == "cancel" then
			state.wanted, state.count = nil, nil
		elseif msg == "confirm" then
			local wanted = state.wanted
			if wanted and state.count then
				state.wanted, state.count = nil, nil
				return state, ask { keep_chats = wanted, confirm = true, id = "settings:set" }
			end
		elseif type(msg) ~= "table" then
			return state
		elseif msg.limit then
			state.picking, state.problem = false, nil
			return state, set(state, props, "days", tonumber(msg.limit) or 0)
		elseif msg.agreed then
			-- What an agent asked for, and the user said yes to in the app's own
			-- dialog: there is nothing left to confirm here.
			local new: any = table.clone(keep_of(props))
			for field, value in msg.agreed do
				new[field] = value
			end
			state.wanted, state.count, state.problem = nil, nil, nil
			state.tried += 1
			return state, ask { keep_chats = new, confirm = true, id = "settings:set" }
		elseif msg.keep then
			state.problem = nil
			return state, set(state, props, msg.keep, msg.on == true)
		elseif msg.examples ~= nil then
			return state, ask { hide_examples = not msg.examples, id = "settings:examples" }
		elseif msg.mends ~= nil then
			return state, ask { mend_windows = msg.mends, id = "settings:mends" }
		elseif type(msg.reply) == "string" then
			local tried = string.match(msg.reply, "^settings:try:(%d+)$")
			if tried and tonumber(tried) ~= state.tried then
				return state
			elseif not msg.ok then
				state.wanted, state.count = nil, nil
				state.problem = msg.error or "The setting could not be changed."
			elseif tried and state.wanted then
				state.count = msg.would_delete or 0
			end
		end
		return state
	end,

	build = function(props: Props, state: State)
		-- Only the mounted page draws these. Its parent also loads this file.
		local dropdown = use "dropdown"
		local settings_row = use "settings-row"
		local switch = use "switch"
		local quick = props.quick
		local keep = state.wanted or keep_of(props)
		local examples = props.examples
		local warning: any = nil
		if state.wanted and state.count then
			local count = state.count
			warning = ui.column {
				class = "settings-warning",
				shrink = false,
				ui.text {
					if count == 0
						then `No chat is older than {age(keep.days)} now. From then on, chats that old are deleted.`
						else `{plural(count)} {if count == 1 then "is" else "are"} older than {age(keep.days)} and would be deleted now.`,
					size = "small",
					wrap = true,
				},
				ui.row {
					gap = "small",
					ui.button { if count == 0 then "Delete Old Chats" else `Delete {if count == 1 then "1 Chat" else `{count} Chats`}`, small = true, variant = "danger", msg = "confirm" },
					ui.button { "Cancel", small = true, variant = "ghost", msg = "cancel" },
				},
			}
		end
		local off = props.keep == nil
		local never = keep.days == 0
		return ui.column {
			gap = "none",
			-- Keep the shortcut controls with the other rows in this instance.
			-- The guarded parent still handles the settings and their replies.
			quick and settings_row {
				title = "Show in menu bar",
				description = "Open a new chat window from any app.",
				switch {
					accessibility_label = "Show in menu bar",
					on = quick.on,
					disabled = not quick.available,
					to = if quick.available then "parent" else nil,
					msg = { menu_bar = not quick.on },
				},
			},
			quick and settings_row {
				title = "New chat shortcut",
				description = "Opens a new chat window from any app, while Simple is open.",
				(use "shortcut-field") {
					accessibility_label = "New chat shortcut",
					id = "new-chat-keys", event = "keys_field", to = "parent",
					value = quick.keys, recording = quick.recording, clearable = true, width = 180,
				},
			},
			quick and quick.taken and ui.text { "Another app has this shortcut. Pick another one.", size = "small", tone = "warning", wrap = true },
			props.problem and ui.text { props.problem, size = "small", tone = "warning", wrap = true },
			settings_row {
				title = "Delete old chats",
				description = "Counted from the last message in each.",
				dropdown { accessibility_label = "Delete old chats", open = state.picking, toggle = "limits", dismiss = "limits-away", event = "limit", selected = tostring(keep.days), value = if keep.days ~= 0 and keep.days ~= 30 and keep.days ~= 90 and keep.days ~= 365 then `After {keep.days} days` else nil, options = LIMITS, width = 160, align = "end", disabled = off },
			},
			settings_row {
				title = "Always keep favorites",
				description = "However old they are.",
				switch { accessibility_label = "Always keep favorites", on = keep.favorites, disabled = off or never, msg = { keep = "favorites", on = not keep.favorites } },
			},
			settings_row {
				title = "Always keep chats in folders",
				description = "Only chats you never filed are deleted.",
				switch { accessibility_label = "Always keep chats in folders", on = keep.filed, disabled = off or never, msg = { keep = "filed", on = not keep.filed } },
			},
			settings_row {
				title = "Show examples",
				description = "Show previews in new chats and on the Apps page. You can always browse the full gallery in Apps.",
				switch { accessibility_label = "Show examples", on = examples ~= nil and not examples.hidden, disabled = examples == nil, msg = { examples = examples ~= nil and examples.hidden == true } },
			},
			settings_row {
				title = "Repair windows that break",
				description = "An agent fixes the error in the background, and the fix is tried on a copy first. You can undo it.",
				border = false,
				switch { accessibility_label = "Repair windows that break", on = props.mends == true, disabled = props.mends == nil, msg = { mends = not props.mends } },
			},
			state.problem and ui.text { state.problem, size = "small", tone = "warning", wrap = true },
			warning,
		}
	end,
}
