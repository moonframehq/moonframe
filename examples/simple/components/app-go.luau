-- Where the shell goes when asked to open another app of the activity bar or
-- a saved UI, and back: a hub app whose cards open the others, each with
-- "← Hub". The shell's `update` can't see the apps or the saved UIs, so it
-- hands this the ask as `"app-go#go"`, and this, drawn with them, checks it.
--
-- It hears one target, from a window on the topic `simple/go`, the app bar's
-- back button or a `simple://` link (all through the shell's `{ go = ... }`):
--   { app = "<id>" }   an app of the bar: an `id` of `simple-apps`' `all`
--   { saved = "<id>" } a saved UI, beside a new chat as a click opens it
--   { back = true }    what showed before the last of those, if still there
-- and answers the shell with what it already does for a click, `{ activity }`
-- or `{ open_ui }`, with `from`, the way back. An id that is not there is
-- dropped: it starts no agent and opens nothing else. It draws nothing.

type Target = { app: string?, saved: string?, back: boolean? }

type Props = {
	id: string?,
	-- What `simple-apps` returned.
	apps: any,
	-- The shell's `app`, for the saved UIs and the mods there are.
	app: any,
	-- The shell's: the app shown, if one does, and the way back.
	state: { app: string?, opened: string?, from: any? },
}

-- What shows now, as a way back to it, or nil for the chats.
local function here(props: Props): any
	local shown = props.state.app and props.apps.all[props.state.app]
	if shown then
		return { app = shown.id, title = shown.title }
	end
	local opened = props.state.opened
	for _, saved in (props.app and props.app.chat and props.app.chat.saved) or {} do
		if saved.id == opened then
			return { saved = saved.id, title = saved.name }
		end
	end
	return nil
end

-- The shell's message for `target`, if it names what is there.
local function going(props: Props, target: Target, from: any): any
	if type(target.app) == "string" and props.apps.all[target.app] then
		return { activity = target.app, from = from }
	end
	if type(target.saved) ~= "string" or not table.find((props.app and props.app.mods) or {}, target.saved) then
		return nil
	end
	for _, saved in (props.app and props.app.chat and props.app.chat.saved) or {} do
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
	when = "Simple's shell only: it hears `{ app }`, `{ saved }` or `{ back = true }` from the shell.",
	props = {
		["apps"] = "what `simple-apps` returned",
		["app"] = "the shell's `app`",
		["state"] = "the shell's state: `app`, `opened` and `from`",
	},
	example = { id = "example", apps = { all = {} }, state = {} },

	init = function()
		return {}
	end,

	update = function(state, msg: any, props: Props)
		if type(msg) ~= "table" then
			return state
		end
		local target: Target = msg
		local from = here(props)
		if target.app ~= nil and target.app == props.state.app then
			-- Already there: the way back stays where it was.
			return state
		elseif target.back == true then
			-- Back to what showed, and no further: there is no way back from it.
			target, from = props.state.from or {}, nil
		end
		local send = going(props, target, from)
		return state, if send then { { to = "parent", msg = send } } else nil
	end,

	build = function()
		return ui.row {}
	end,
}
