-- Reusable typed shelf presentation for host-scoped object references.
-- Renders ordered display references, explicit active/offline/expired/revoked
-- states, an explicit chooser when multiple players match, and standard
-- foreign export controls. Cabinet's local path shelf stays separate.

export type ShelfCandidate = {
	app: string,
	title: string,
	instance: string,
	command: string,
	generation: string,
	enabled: boolean,
}

export type ShelfEntry = {
	id: string,
	label: string,
	kind: string,
	origin: string,
	provider: string,
	revision: string,
	representations: { string },
	exports: { string },
	state: string,
	order: string,
}

export type PendingChoice = {
	item: string,
	command: string,
	candidates: { ShelfCandidate },
}

export type Props = {
	available: boolean,
	items: { ShelfEntry },
	players: { ShelfCandidate },
	preference: string?,
	pending_choice: PendingChoice?,
	status_text: string?,
	status_tone: ("muted" | "success" | "warning" | "danger")?,
}

local function state_tone(state: string): "success" | "warning" | "danger" | "muted"
	if state == "active" then
		return "success"
	elseif state == "offline" or state == "expired" then
		return "warning"
	elseif state == "revoked" then
		return "danger"
	end
	return "muted"
end

local function state_label(state: string): string
	if state == "active" then
		return "Active"
	elseif state == "offline" then
		return "Offline"
	elseif state == "expired" then
		return "Expired"
	elseif state == "revoked" then
		return "Revoked"
	end
	return state
end

return component {
	title = "Typed Desktop Shelf",
	category = "Navigation",
	icon = "layers",
	description = "Host-scoped typed shelf showing display references, owner states, explicit player choice and foreign exports.",
	when = "In an opted-in desktop host exposing app.desktop_shelf.",
	props = {
		available = "whether the opted-in host shelf provider is connected",
		items = "ordered display references (no paths, bytes or grants)",
		players = "registered eligible players in the host directory",
		preference = "optional saved preferred player app ID",
		pending_choice = "explicit player chooser state when multiple players match",
		status_text = "latest private reply summary",
		status_tone = "tone for the status banner",
	},
	example = {
		available = true,
		items = {
			{
				id = "item-1",
				label = "Pacific.wav",
				kind = "audio",
				origin = "cabinet",
				provider = "fs",
				revision = "1",
				representations = { "audio/wav" },
				exports = { "audio/wav" },
				state = "active",
				order = "1",
			},
		},
		players = {},
	},
	build = function(props: Props)
		local available = props.available == true
		local items = props.items or {}
		local players = props.players or {}
		local pending = props.pending_choice

		if not available then
			return ui.column {
				grow = true,
				align = "center",
				justify = "center",
				gap = "small",
				style = { padding = 16 },
				ui.icon { "layers", size = 28, tone = "muted" },
				ui.text { "Shared Shelf Unavailable", size = "large", weight = "semibold" },
				ui.text {
					"Open the Shared Shelf example to connect Cabinet and Studio.",
					tone = "muted",
				},
			}
		end

		local pending_name = "this recording"
		local rows: { any } = {}
		for _, item in items do
			if pending and item.id == pending.item then pending_name = item.label end
			local active = item.state == "active"
			local expired = item.state == "expired"
			local can_export = active and #item.exports > 0
			local can_play = active and item.kind == "audio"

			local actions: { any } = {}
			if can_play then
				table.insert(actions, ui.button {
					"Play",
					icon = "play",
					small = true,
					variant = "outline",
					msg = { shelf_action = "choose_play", item = item.id },
				})
			end
			if can_export then
				table.insert(actions, ui.button {
					"Export",
					icon = "share",
					small = true,
					variant = "ghost",
					msg = { shelf_action = "export_foreign", item = item.id, media_type = item.exports[1] },
				})
			end
			if expired then
				table.insert(actions, ui.button {
					"Relink",
					icon = "refresh-cw",
					small = true,
					variant = "outline",
					msg = { shelf_action = "relink", item = item.id },
				})
			end
			if active then
				table.insert(actions, ui.button {
					"Revoke",
					small = true,
					variant = "ghost",
					msg = { shelf_action = "revoke", item = item.id },
				})
			end
			table.insert(actions, ui.button {
				"Remove",
				icon = "x",
				small = true,
				variant = "ghost",
				msg = { shelf_action = "remove", item = item.id },
			})

			table.insert(rows, ui.row {
				gap = "small",
				align = "center",
				style = { padding = { 10, 12 }, radius = 8, border = true, border_color = "border" },
				ui.icon { if item.kind == "audio" then "file-music" else "file", size = 20, tone = "accent" },
				ui.column {
					grow = true,
					gap = "none",
					ui.row {
						gap = "small",
						align = "center",
						ui.text { item.label, weight = "semibold", truncate = true },
						ui.badge { state_label(item.state), tone = state_tone(item.state) },
					},
					ui.text {
						`{item.origin}  ·  {item.kind}  ·  Revision {item.revision}`,
						size = "small",
						tone = "muted",
					},
				},
				ui.row { gap = "small", align = "center", table.unpack(actions) },
			})
		end

		if #rows == 0 then
			table.insert(rows, ui.text {
				"Your shelf is empty.",
				tone = "muted",
			})
		end

		local chooser: any = nil
		if pending then
			local picks: { any } = {}
			for _, candidate in pending.candidates do
				table.insert(picks, ui.button {
					candidate.title,
					icon = "headphones",
					small = true,
					variant = "outline",
					msg = {
						shelf_action = "pick_player",
						item = pending.item,
						command = pending.command,
						app = candidate.app,
						instance = candidate.instance,
						generation = candidate.generation,
					},
				})
			end
			table.insert(picks, ui.button {
				"Cancel",
				small = true,
				variant = "ghost",
				msg = { shelf_action = "dismiss_chooser" },
			})
			chooser = ui.column {
				gap = "small",
				style = {
					padding = 10,
					radius = 8,
					border = true,
					border_color = "accent/45",
					background = "accent/6",
				},
				ui.text {
					`Play {pending_name} with…`,
					weight = "semibold",
					size = "small",
				},
				ui.row { gap = "small", align = "center", table.unpack(picks) },
			}
		end

		local preferred = "Ask each time"
		for _, player in players do
			if props.preference == player.app then preferred = player.title end
		end
		local pref_bar: { any } = {
			ui.text {
				`Default player   {preferred}`,
				size = "small",
				tone = "muted",
			},
		}
		if props.preference then
			table.insert(pref_bar, ui.button {
				"Ask each time",
				small = true,
				variant = "ghost",
				msg = { shelf_action = "clear_preference" },
			})
		end
		for _, player in players do
			if player.enabled and player.app ~= props.preference then
				table.insert(pref_bar, ui.button {
					`Use {player.title}`,
					small = true,
					variant = "ghost",
					msg = { shelf_action = "set_preference", app = player.app },
				})
			end
		end

		return ui.column {
			grow = true,
			gap = "normal",
			style = { padding = 14 },
			ui.row {
				align = "center",
				gap = "small",
				ui.icon { "layers", size = "small", tone = "accent" },
				ui.text { `Shared Shelf`, size = "large", weight = "semibold" },
				ui.spacer(),
				ui.badge { `{#players} players`, tone = "muted" },
			},
			ui.row { gap = "small", align = "center", table.unpack(pref_bar) },
			chooser,
			if props.status_text then ui.text {
				props.status_text,
				size = "small",
				tone = props.status_tone or "muted",
			} else nil,
			ui.column { grow = true, scroll = "y", gap = "small", table.unpack(rows) },
		}
	end,
}
