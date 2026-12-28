-- Where the shell goes when asked to open another app of the activity bar or
-- a saved UI, and back: a hub app whose cards open the others, each with
-- "← Hub". The shell's `update` can't see the apps or the saved UIs, so it
-- hands this the ask as `"app-go#go"`, and this, drawn with them, checks it.
--
-- It hears one target, from a window on the topic `simple/go`, the app bar's
-- back button or a `simple://` link (all through the shell's `{ go = ... }`):
--   { app = "<id>" }   an app of the bar: an `id` of `simple-apps`' `all`
--   { saved = "<id>" } a saved UI, beside a new chat as a click opens it
--   { chats = true }   the chats, from the app shown
--   { back = true }    what showed before the last of those, if still there
-- and answers the shell with what it already does for a click, `{ activity }`
-- or `{ open_ui }`, with `from`, the way back. An id that is not there is
-- dropped: it starts no agent and opens nothing else. `from` says `asked`, so
-- the chat beside a saved UI opened so starts no agent before the user sends.
-- An ask that comes before the chat service has told what there is (a link
-- that started Simple) waits for it, then is checked. It draws nothing else.

local simple_once = use "simple-once"

type Target = { app: string?, saved: string?, back: boolean?, chats: boolean? }

type Props = {
	id: string?,
	-- What `simple-apps` returned.
	apps: any,
	-- `app.chat.saved` and `app.mods`: the saved UIs and the mods there are.
	saved: { any }?,
	mods: { string }?,
	-- Whether the chat service has told what there is: `app.chat`.
	ready: boolean?,
	-- The shell's: the app shown, if one does, and the way back.
	state: { app: string?, opened: string?, from: any? },
}

-- What shows now, as a way back to it, or nil for the chats.
local function here(props: Props): any
	local shown = props.state.app and props.apps.all[props.state.app]
	if shown then
		return { app = shown.id, title = shown.title, asked = true }
	end
	local opened = props.state.opened
	for _, saved in props.saved or {} do
		if saved.id == opened then
			return { saved = saved.id, title = saved.name, asked = true }
		end
	end
	return { asked = true }
end

-- The shell's message for `target`, if it names what is there.
local function going(props: Props, target: Target, from: any): any
	if type(target.app) == "string" and props.apps.all[target.app] then
		return { activity = target.app, from = from }
	end
	if type(target.saved) ~= "string" or not table.find(props.mods or {}, target.saved) then
		return nil
	end
	for _, saved in props.saved or {} do
		if saved.id == target.saved then
			return { open_ui = saved.id, from = from }
		end
	end
	return nil
end

return component {
	title = "App Go",
	category = "Simple",
	icon = "arrow-left-right",
	description = "Opens an app of the activity bar or a saved UI when a window or a link asks, and goes back.",
	when = "Simple's shell only: it hears `{ app }`, `{ saved }`, `{ chats = true }` or `{ back = true }` from the shell.",
	props = {
		["apps"] = "what `simple-apps` returned",
		["saved"] = "`app.chat.saved`, the saved UIs",
		["mods"] = "`app.mods`, the mods there are",
		["ready"] = "`app.chat` is there: until then an ask waits",
		["state"] = "the shell's state: `app`, `opened` and `from`",
	},
	example = { id = "example", apps = { all = {} }, state = {} },

	init = function()
		return {}
	end,

	update = function(state, msg: any, props: Props)
		-- A new ask takes the place of one still waiting: the newest wins. What
		-- is not an ask (the topic cleared after one) leaves it be.
		if msg == "retry" then
			msg, state.waiting = state.waiting, nil
		end
		if type(msg) ~= "table" then
			return state
		end
		state.waiting = nil
		local target: Target = msg
		if target.chats == true then
			return state, { { to = "parent", msg = { activity = false } } }
		end
		local from = here(props)
		if target.app ~= nil and target.app == props.state.app then
			-- Already there: the way back stays where it was.
			return state
		elseif target.back == true then
			-- Back to what showed, and no further: there is no way back from it.
			target, from = props.state.from or {}, { asked = true }
		end
		local send = going(props, target, from)
		if not send and not props.ready then
			-- What it names may not be known yet: the last ask waits.
			state.waiting, state.n = target, (state.n or 0) + 1
			return state
		end
		return state, if send then { { to = "parent", msg = send } } else nil
	end,

	-- Once the chat service has told what there is, a waiting ask is tried.
	build = function(props: Props, state: any)
		if state.waiting and props.ready then
			return simple_once { id = `retry-{state.n}`, msg = "retry" }
		end
		return ui.row {}
	end,
}
