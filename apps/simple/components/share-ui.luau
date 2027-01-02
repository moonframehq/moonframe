-- A saved snapshot has no need of the live chat or its current window.
local dialog = use "dialog"
local attachment: any = use "workflow-attachment" {}

type Props = { saved: string, name: string, updated: string, missing_board: boolean?, mac: boolean? }
type State = { purpose: string?, pack: any, picking: boolean, pending: string?, problem: string?, saved: string?, omitted: boolean? }

local function send(state: State, props: Props, path: string?): (State, { any })
	state.pending = if path then "save" else "share"
	return state, { { to = "provider:chat", msg = { send_ui = props.saved, updated = props.updated, id = state.pending, to = path, purpose = state.purpose, attachment = state.pack and state.pack.included } } }
end

return component(attachment.private {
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
		if not state.pending and not state.picking and attachment.hears(msg) then
			if type(msg) == "table" and not state.pack then return nil, nil end
			state.saved, state.problem, state.omitted = nil, nil, nil
			if msg == "detach" then
				state.pack = nil
				return state, nil
			end
			state.pack = state.pack or {}
			return state, attachment.update(state.pack, msg)
		end
		if type(msg) == "table" then
			if msg.msg == "purpose" and not state.pending and not state.picking then
				state.purpose, state.saved, state.problem = msg.value, nil, nil
				return state, nil
			elseif msg.picked and state.picking then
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
		if state.pack and not state.pack.included then return nil, nil end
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

	build = function(props: Props, state: State, app: any)
		local mac = props.mac
		local busy = state.picking or state.pending ~= nil
		local reviewing = state.pack and not state.pack.included
		return dialog {
			open = true,
			title = `Share “{props.name}”`,
			height = if reviewing then math.clamp(((app and app.window.height) or 560) - 170, 180, 390) else nil,
			icon = "share",
			dismiss = "dismiss",
			plain = true,
			hint = false,
			close = false,
			buttons = {
				{ label = "Done", variant = "ghost", msg = "dismiss", disabled = busy },
				{ label = "Save…", variant = if mac then "outline" else "primary", msg = "save", disabled = busy or reviewing },
				mac and { label = "Share…", variant = "primary", msg = "share", disabled = busy or reviewing } or nil,
			},
			ui.text { "They can use their own copy in Simple. Your chat stays private. The .simple file leaves out APP.md.", wrap = true },
			ui.text { "Check the UI for private information first. The file includes its code, pictures and saved values, including what you typed.", size = "small", tone = "muted", wrap = true },
			if not busy and not reviewing then ui.input { id = "share-purpose", value = state.purpose or "", change = "purpose", placeholder = "What is this app for? (optional, shared with the recipient)" } else nil,
			if not busy and app and app.window.platform ~= "windows" then attachment.sender(state.pack) else nil,
			props.missing_board and ui.text { "This copy will leave out shared diagram contents. The saved UI only has a link to the board.", size = "small", tone = "warning", wrap = true },
			state.pending and ui.text { "Making a copy…", size = "small", tone = "muted" },
			state.problem and ui.text { state.problem, tone = "danger", wrap = true },
			state.saved and ui.text { `Saved to {state.saved}`, size = "small", wrap = true },
			state.omitted and ui.text { "Some files could not be included.", size = "small", tone = "danger" },
		}
	end,
})
