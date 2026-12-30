-- A saved snapshot has no need of the live chat or its current window.
local dialog = use "dialog"

type Props = { saved: string, name: string, updated: string, missing_board: boolean?, mac: boolean? }
type State = { picking: boolean, pending: string?, problem: string?, saved: string?, omitted: boolean? }

local function send(state: State, props: Props, path: string?): (State, { any })
	state.pending = if path then "save" else "share"
	return state, { { to = "provider:chat", msg = { send_ui = props.saved, updated = props.updated, id = state.pending, to = path } } }
end

return component {
	title = "Share Saved UI",
	category = "Simple",
	icon = "share",
	guarded = true,
	description = "Saves or shares a .simple file with just the saved window and its data.",
	when = "Saved UIs only. The parent closes it on dismiss-share.",
	props = {
		["missing_board"] = "a shared diagram has no saved contents",
		["mac"] = "the system has a share menu",
		["saved"] = "the bookmark id",
		["name"] = "its name",
		["updated"] = "the revision listed when sharing started",
	},
	example = { id = "example", saved = "saved-1", name = "Run calendar", updated = "123" },

	init = function(): State
		return { picking = false }
	end,

	update = function(state: State, msg: any, props: Props): (State?, { any }?)
		if type(msg) == "table" then
			if msg.picked and state.picking then
				state.picking = false
				if msg.path then
					return send(state, props, msg.path)
				end
				return state, nil
			elseif msg.action == "send_ui" and state.pending and msg.reply == state.pending then
				state.pending = nil
				if not msg.ok then
					state.problem = msg.error or "Could not make a copy."
				else
					state.omitted = #(msg.left_out or {}) > (if props.missing_board then 1 else 0)
					if msg.reply == "share" then
						return state, { { to = "app:share", msg = { files = { msg.path } } } }
					end
					state.saved = msg.path
				end
				return state, nil
			end
			return nil, nil
		end
		if state.picking or state.pending then
			return nil, nil
		elseif msg == "dismiss" then
			return state, { { to = "parent", msg = "dismiss-share" } }
		end
		state.problem, state.saved, state.omitted = nil, nil, nil
		if msg == "share" then
			return send(state, props, nil)
		elseif msg == "save" then
			local clean = string.gsub(props.name, '[/\\:%c*?"<>|]', " ")
			local name = string.match(clean, "^[%s%.]*(.-)[%s%.]*$") or ""
			state.picking = true
			return state, { { to = "app:pick", msg = { kind = "save", name = `{if name == "" then "Saved UI" else name}.simple`, prompt = "Save", reply = { picked = true } } } }
		end
		return nil, nil
	end,

	build = function(props: Props, state: State)
		local mac = props.mac
		local busy = state.picking or state.pending ~= nil
		return dialog {
			open = true,
			title = `Share “{props.name}”`,
			icon = "share",
			dismiss = "dismiss",
			plain = true,
			hint = false,
			close = false,
			buttons = {
				{ label = "Done", variant = "ghost", msg = "dismiss", disabled = busy },
				{ label = "Save…", variant = if mac then "outline" else "primary", msg = "save", disabled = busy },
				mac and { label = "Share…", variant = "primary", msg = "share", disabled = busy } or nil,
			},
			ui.text { "They can open this .simple file in Simple and use their own copy. Your chat stays private.", wrap = true },
			ui.text { "Check the UI for private information first. The file includes its code, pictures and saved values, including what you typed.", size = "small", tone = "muted", wrap = true },
			props.missing_board and ui.text { "This copy will leave out shared diagram contents. The saved UI only has a link to the board.", size = "small", tone = "warning", wrap = true },
			state.pending and ui.text { "Making a copy…", size = "small", tone = "muted" },
			state.problem and ui.text { state.problem, tone = "danger", wrap = true },
			state.saved and ui.text { `Saved to {state.saved}`, size = "small", wrap = true },
			state.omitted and ui.text { "Some files could not be included.", size = "small", tone = "danger" },
		}
	end,
}
