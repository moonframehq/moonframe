-- The shell owns both round trips. The bookmark and Saved UIs may be gone
-- before a window snapshot or the provider's answer comes back.
local apps_asks = use "apps-asks"
local pages: any = apps_asks { data = true }

type Props = { state: any, msg: any }

return component {
	title = "Home Requests",
	category = "Simple",
	icon = "house",
	description = "Keeps changes to the launch choice alive across navigation.",
	when = "Simple's shell update only. Returns its outgoing messages.",
	props = {
		["state"] = "the shell state whose launch choice may change",
		["msg"] = "a launch choice, a Home save or a saved UI deletion reply",
	},
	example = {},

	build = function(props: Props): any
		local state, msg = props.state, props.msg
		if not state then
			return ui.row {}
		end
		if msg.start_with or msg.save_home then
			-- A slower save must never override a more recent choice.
			state.home_choice = (state.home_choice or 0) + 1
			if msg.start_with then
				state.start = msg.value or msg.start_with
				return {}
			end
			local ask = msg.save_home
			ask.id = { home = state.home_choice, seat = state.current }
			return { { to = "app:window-state", msg = { mod = msg.mod, id = "shown", sketch = true, reply = { home_snapshot = ask } } } }
		end
		if msg.home_snapshot then
			local ask = msg.home_snapshot
			ask.state, ask.sketch = msg.state, msg.sketch
			return { { to = "provider:chat", msg = ask } }
		end
		if msg.action == "delete_ui" then
			-- The last saved UI's number can be given out again.
			if msg.ok and msg.saved == state.start then
				state.start = "home"
			end
			local shown = pages.shown(state)
			-- The saved UIs say themselves why one is still there.
			if not (shown and state.place == "saved") then
				state.refused = if msg.ok then nil else msg.error
			end
			local sends: { any } = if shown then { { to = pages.PAGE, msg = msg } } else {}
			if msg.ok and msg.saved then
				-- A window of it has nothing left to show, nor would what it
				-- was installed as.
				table.insert(sends, { to = "app:window", msg = { close = msg.saved, id = "shown" } })
				table.insert(sends, { to = "app:launcher", msg = { remove = msg.saved } })
			end
			return sends
		end
		local reply = msg.reply
		if type(reply) ~= "table" or not reply.home then
			return {}
		end
		local sends = {}
		if msg.ok then
			if reply.home == state.home_choice then
				state.start = msg.saved
			end
			table.insert(sends, { to = "app:window-restore", msg = { mod = msg.saved, id = "shown", state = msg.state } })
		end
		if reply.seat and reply.seat == state.current and not state.app then
			table.insert(sends, { to = `ui-bookmark#versions-{reply.seat}`, msg = { action = "home_saved", ok = msg.ok, error = msg.error } })
		elseif not msg.ok then
			state.refused = msg.error
		end
		return sends
	end,
}
