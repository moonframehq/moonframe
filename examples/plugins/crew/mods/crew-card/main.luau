-- What a chat's agent proposes for the crew, over the message box of that chat:
-- a name, what it will do and its face. The first time, the user picks how all
-- of them are drawn. Only a click here adds one, and the `crew` mod keeps it.

local crew_face = use "crew-face"

-- `chat` is the one the window shows, `panel` the one an app's panel shows over
-- it.
type State = { crew: any, chat: string?, panel: string?, look: string? }

local LOOKS = { { id = "line", label = "Line" }, { id = "round", label = "Round" }, { id = "pixel", label = "Pixel" } }

local function of(list: { any }?, chat: string?): any
	for _, member in list or {} do
		if member.chat == chat then
			return member
		end
	end
	return nil
end

return mod<<State>> {
	region = "chat",
	title = "Crew card",
	guarded = "package",
	subscribe = { "simple/chats", "shell/panel-chat" },

	styles = {
		[".crew-card"] = { background = "card", border = "all", border_color = "border", radius = 12, padding = 14, gap = 12 },
		[".crew-look"] = { border = "all", border_color = "border", radius = 10, padding = 10, gap = 6 },
		[".crew-look:hover"] = { background = "list-hover" },
		[".crew-look:selected"] = { border_color = "accent" },
	},

	init = function(previous: any)
		return previous or {}
	end,

	update = function(state, msg)
		if type(msg) ~= "table" then
			return state
		elseif msg.topic == "simple/chats" then
			state.chat = msg.value and msg.value.current
		elseif msg.topic == "shell/panel-chat" then
			state.panel = msg.value or nil
		elseif msg.crew then
			state.crew = msg.crew
		elseif msg.look then
			state.look = msg.look
		end
		return state
	end,

	view = function(state)
		local crew = state.crew or {}
		local chat = state.panel or state.chat
		local member = of(crew.proposed, chat)
		if not member then
			return ui.row {}
		end
		local look = if crew.picked then crew.look else state.look or crew.look
		local again = of(crew.members, chat) ~= nil
		local looks: { any } = {}
		for _, one in if crew.picked then {} else LOOKS do
			table.insert(looks, ui.column {
				key = one.id,
				class = "crew-look",
				selected = one.id == look,
				grow = true,
				align = "center",
				msg = { look = one.id },
				crew_face { face = member, look = one.id, state = "working", size = 48 },
				ui.text { one.label, size = "small", tone = "muted" },
			})
		end
		return ui.column {
			class = "crew-card",
			shrink = false,
			ui.row {
				align = "center",
				gap = "normal",
				crew.picked and crew_face { face = member, look = look, state = "working", size = 48 },
				ui.column {
					grow = true,
					gap = "none",
					ui.text { if again then `Change {member.name} in your crew?` else `Add {member.name} to your crew?`, weight = "semibold", wrap = true },
					ui.text { member.about, size = "small", tone = "muted", wrap = true },
				},
			},
			#looks > 0 and ui.row { gap = "small", table.unpack(looks) },
			ui.row {
				align = "center",
				gap = "small",
				ui.text { "For another face, ask below.", size = "small", tone = "muted" },
				ui.spacer(),
				ui.button { "Not now", small = true, variant = "ghost", to = "crew", msg = { refuse = member.chat } },
				ui.button {
					if again then "Change" else `Add {member.name}`,
					small = true,
					variant = "primary",
					to = "crew",
					msg = { join = member.chat, look = look },
				},
			},
		}
	end,
}
