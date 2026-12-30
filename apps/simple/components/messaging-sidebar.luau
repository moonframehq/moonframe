local channel_row = use "channel-row"
local dm_row = use "dm-row"
local search_field = use "search-field"
local segmented = use "segmented"

local function section(title: string, count: number, kind: string, localOnly: boolean): Element
	return ui.row {
		align = "center", shrink = false, style = { padding = { 6, 6, 2, 6 } },
		ui.text { title, weight = "semibold", size = "small" },
		ui.text { tostring(count), tone = "muted", size = "small" },
		ui.spacer(),
		localOnly and ui.button {
			icon = "plus", variant = "ghost", small = true, msg = { create = kind },
			tooltip = if kind == "channel" then "New channel" else "New contact",
		},
	}
end

local function rows(ctx: any, state: any): Element
	local channels: { Element }, contacts: { Element } = {}, {}
	local query = string.lower(state.query)
	for _, room in ctx.data.rooms do
		local draft = state.drafts[room.id] ~= nil
		if state.filter == "drafts" and not draft then continue end
		if state.filter == "unread" and room.unread == 0 then continue end
		if not string.find(string.lower(room.name .. " " .. (room.topic or "")), query, 1, true) then continue end
		local msg = { select = room.id, epoch = state.epoch }
		local selected = state.selected == room.id
		if room.kind == "channel" then
			table.insert(channels, channel_row {
				name = room.name, selected = selected, unread = room.unread > 0,
				mentions = room.unread, msg = msg,
				actions = if draft then { ui.icon { name = "pencil", size = "small", tooltip = "Draft" } } else nil,
			})
			continue
		end
		local latest = room.messages[#room.messages]
		local preview = if draft then "Draft" elseif latest then (if latest.mine then "You: " else "") .. latest.text
			elseif room.unloaded then "Open conversation" else "No messages yet"
		table.insert(contacts, dm_row {
			name = room.name, selected = selected, presence = room.presence,
			unread = room.unread > 0, mentions = room.unread, msg = msg,
			preview = preview, time = latest and latest.time,
		})
	end
	return ui.column {
		gap = "none", shrink = false,
		not ctx.relay and section("Channels", #channels, "channel", not ctx.connected),
		not ctx.relay and ui.column { gap = "none", table.unpack(channels) },
		section(if ctx.relay then "Contacts" else "Direct messages", #contacts, "dm", not ctx.connected),
		ui.column { gap = "none", table.unpack(contacts) },
		#contacts + #channels == 0 and ui.text {
			if #ctx.data.rooms == 0 then "No conversations yet" else "No matching conversations",
			size = "small", tone = "muted", style = { padding = 8 },
		},
	}
end

local function creation(state: any): Element
	local label = if state.creating == "dm" then "Contact name" else "Channel name"
	return ui.column {
		shrink = false, gap = "small", style = { padding = 6 },
		ui.input { id = "messaging-name", placeholder = label, value = state.name, change = { name = true }, focus = true },
		state.error and ui.text { state.error, tone = "danger", size = "small", wrap = true },
		ui.row {
			ui.button { "Cancel", variant = "ghost", small = true, msg = { create = "cancel" } },
			ui.spacer(),
			ui.button { "Create", small = true, variant = "primary", msg = { add = true } },
		},
	}
end

return component {
	example = { preview = true },
	build = function(props: any): any
		if props.preview then return ui.text "Channels and contacts" end
		local ctx, state = props.ctx, props.session
		local list = ui.memo("messaging-rows", {
			ctx.data, state.revision, state.epoch, state.selected or "", state.query, state.filter, state.badges,
		}, function() return rows(ctx, state) end)
		return ui.column {
			class = "messaging-sidebar", width = if state.narrow then nil else 242,
			grow = state.narrow == true, shrink = false,
			ui.row {
				align = "center", shrink = false, gap = "small",
				ui.icon { name = "messages-square", tone = "accent" },
				ui.text { props.title, weight = "semibold", truncate = true },
			},
			search_field {
				id = "messaging-filter", icon = true, value = state.query, placeholder = "Filter conversations",
				change = { query = true }, cancel = { query = true },
			},
			segmented {
				small = true, selected = state.filter, event = "filter",
				options = {
					{ id = "all", label = "All" }, { id = "unread", label = "Unread" }, { id = "drafts", label = "Drafts" },
				},
			},
			state.creating and creation(state),
			ui.column { grow = true, scroll = true, gap = "none", list },
			not ctx.connected and ui.text {
				"Local only · saved on this device", size = "small", tone = "muted", wrap = true,
			},
		}
	end,
}
