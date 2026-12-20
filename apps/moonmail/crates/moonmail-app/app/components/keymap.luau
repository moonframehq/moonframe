-- Single-source-of-truth keymap bridge for Luau.
-- The generated table below is verified byte-for-byte against
-- `moonmail-core/src/keymap.rs` by `keymap_lint`.

-- BEGIN GENERATED KEYMAP (moonmail-core/src/keymap.rs)
local ACTIONS = {
	["mail.compose"] = { label = "New Message", category = "Composing", scopes = { "global" }, keys = { "secondary-n" }, mac = { "⌘N" }, desktop = { "Ctrl+N" } },
	["mail.forward"] = { label = "Forward", category = "Composing", scopes = { "mail_list", "reader" }, keys = { "secondary-shift-f" }, mac = { "⇧⌘F" }, desktop = { "Ctrl+Shift+F" } },
	["composer.send"] = { label = "Send Message", category = "Composing", scopes = { "composer" }, keys = { "secondary-enter" }, mac = { "⌘↩" }, desktop = { "Ctrl+Enter" } },
	["mail.next"] = { label = "Next Message", category = "Navigation", scopes = { "mail_list", "reader" }, keys = { "secondary-down", "j" }, mac = { "⌘↓", "J" }, desktop = { "Ctrl+Down", "J" } },
	["mail.prev"] = { label = "Previous Message", category = "Navigation", scopes = { "mail_list", "reader" }, keys = { "secondary-up", "k" }, mac = { "⌘↑", "K" }, desktop = { "Ctrl+Up", "K" } },
	["mail.next_unread"] = { label = "Next Unread", category = "Navigation", scopes = { "mail_list", "reader" }, keys = { "secondary-alt-down" }, mac = { "⌥⌘↓" }, desktop = { "Ctrl+Alt+Down" } },
	["mail.prev_unread"] = { label = "Previous Unread", category = "Navigation", scopes = { "mail_list", "reader" }, keys = { "secondary-alt-up" }, mac = { "⌥⌘↑" }, desktop = { "Ctrl+Alt+Up" } },
	["mail.next_thread"] = { label = "Next Thread", category = "Navigation", scopes = { "mail_list", "reader" }, keys = { "secondary-shift-down" }, mac = { "⇧⌘↓" }, desktop = { "Ctrl+Shift+Down" } },
	["mail.prev_thread"] = { label = "Previous Thread", category = "Navigation", scopes = { "mail_list", "reader" }, keys = { "secondary-shift-up" }, mac = { "⇧⌘↑" }, desktop = { "Ctrl+Shift+Up" } },
	["nav.history_back"] = { label = "Back", category = "Navigation", scopes = { "mail_list", "reader" }, keys = { "secondary-[" }, mac = { "⌘[" }, desktop = { "Ctrl+[" } },
	["nav.history_forward"] = { label = "Forward", category = "Navigation", scopes = { "mail_list", "reader" }, keys = { "secondary-]" }, mac = { "⌘]" }, desktop = { "Ctrl+]" } },
	["mailbox.go_to"] = { label = "Go to Mailbox…", category = "Navigation", scopes = { "global" }, keys = { "secondary-l" }, mac = { "⌘L" }, desktop = { "Ctrl+L" } },
	["mail.search"] = { label = "Find…", category = "Navigation", scopes = { "mail_list", "reader", "calendar" }, keys = { "secondary-f", "/" }, mac = { "⌘F", "/" }, desktop = { "Ctrl+F", "/" } },
	["view.command_palette"] = { label = "Command Palette…", category = "Navigation", scopes = { "global" }, keys = { "secondary-k" }, mac = { "⌘K" }, desktop = { "Ctrl+K" } },
	["calendar.today"] = { label = "Jump to Today", category = "Navigation", scopes = { "calendar" }, keys = { "t" }, mac = { "T" }, desktop = { "T" } },
	["mail.archive"] = { label = "Archive", category = "Triage & Filing", scopes = { "mail_list", "reader" }, keys = { "secondary-shift-a", "e" }, mac = { "⇧⌘A", "E" }, desktop = { "Ctrl+Shift+A", "E" } },
	["mail.trash"] = { label = "Move to Trash", category = "Triage & Filing", scopes = { "mail_list", "reader" }, keys = { "backspace" }, mac = { "⌫" }, desktop = { "Backspace" } },
	["mail.move_to"] = { label = "Move to Mailbox…", category = "Triage & Filing", scopes = { "mail_list", "reader" }, keys = { "secondary-shift-m" }, mac = { "⇧⌘M" }, desktop = { "Ctrl+Shift+M" } },
	["mail.copy_to"] = { label = "Copy to Mailbox…", category = "Triage & Filing", scopes = { "mail_list", "reader" }, keys = { "secondary-alt-m" }, mac = { "⌥⌘M" }, desktop = { "Ctrl+Alt+M" } },
	["mail.toggle_unread"] = { label = "Mark as Unread", category = "Triage & Filing", scopes = { "mail_list", "reader" }, keys = { "secondary-shift-u" }, mac = { "⇧⌘U" }, desktop = { "Ctrl+Shift+U" } },
	["mail.junk"] = { label = "Report Junk", category = "Triage & Filing", scopes = { "mail_list", "reader" }, keys = { "secondary-shift-j" }, mac = { "⇧⌘J" }, desktop = { "Ctrl+Shift+J" } },
	["mail.not_junk"] = { label = "Mark as Not Junk (Move Out of Junk)", category = "Triage & Filing", scopes = { "mail_list", "reader" }, keys = { "secondary-alt-shift-j" }, mac = { "⌥⇧⌘J" }, desktop = { "Ctrl+Alt+Shift+J" } },
	["mail.mute_thread"] = { label = "Mute Thread", category = "Triage & Filing", scopes = { "mail_list", "reader" }, keys = { "secondary-alt-shift-m" }, mac = { "⌥⇧⌘M" }, desktop = { "Ctrl+Alt+Shift+M" } },
	["mail.select_all"] = { label = "Select All Messages", category = "Triage & Filing", scopes = { "mail_list" }, keys = { "secondary-a" }, mac = { "⌘A" }, desktop = { "Ctrl+A" } },
	["view.toggle_list_position"] = { label = "Toggle Message List Layout", category = "View & Layout", scopes = { "global" }, keys = { "secondary-shift-l" }, mac = { "⇧⌘L" }, desktop = { "Ctrl+Shift+L" } },
	["view.layout_mailmate"] = { label = "MailMate Layout", category = "View & Layout", scopes = { "global" }, keys = { "secondary-1" }, mac = { "⌘1" }, desktop = { "Ctrl+1" } },
	["view.layout_mail"] = { label = "Mail.app Layout", category = "View & Layout", scopes = { "global" }, keys = { "secondary-2" }, mac = { "⌘2" }, desktop = { "Ctrl+2" } },
	["view.layout_moonmail"] = { label = "Moonmail Layout", category = "View & Layout", scopes = { "global" }, keys = { "secondary-3" }, mac = { "⌘3" }, desktop = { "Ctrl+3" } },
	["view.layout_zen"] = { label = "Zen Layout", category = "View & Layout", scopes = { "global" }, keys = { "secondary-4" }, mac = { "⌘4" }, desktop = { "Ctrl+4" } },
	["view.toggle_sidebar"] = { label = "Toggle Sidebar", category = "View & Layout", scopes = { "global" }, keys = { "secondary-alt-s" }, mac = { "⌥⌘S" }, desktop = { "Ctrl+Alt+S" } },
	["view.toggle_agent"] = { label = "Toggle Assistant", category = "View & Layout", scopes = { "global" }, keys = { "secondary-j" }, mac = { "⌘J" }, desktop = { "Ctrl+J" } },
	["reader.zoom_actual"] = { label = "Actual Size", category = "View & Layout", scopes = { "reader" }, keys = { "secondary-0" }, mac = { "⌘0" }, desktop = { "Ctrl+0" } },
	["reader.zoom_in"] = { label = "Zoom In", category = "View & Layout", scopes = { "reader" }, keys = { "secondary-=" }, mac = { "⌘=" }, desktop = { "Ctrl+=" } },
	["reader.zoom_out"] = { label = "Zoom Out", category = "View & Layout", scopes = { "reader" }, keys = { "secondary--" }, mac = { "⌘-" }, desktop = { "Ctrl+-" } },
	["reader.show_raw"] = { label = "Show Raw Message", category = "View & Layout", scopes = { "reader" }, keys = { "secondary-alt-u" }, mac = { "⌥⌘U" }, desktop = { "Ctrl+Alt+U" } },
	["reader.message_safety"] = { label = "Message Safety…", category = "View & Layout", scopes = { "reader" }, keys = { "secondary-shift-i" }, mac = { "⇧⌘I" }, desktop = { "Ctrl+Shift+I" } },
	["mailbox.sync"] = { label = "Sync", category = "Mailboxes & Sync", scopes = { "global" }, keys = { "secondary-r" }, mac = { "⌘R" }, desktop = { "Ctrl+R" } },
	["app.settings"] = { label = "Settings…", category = "Window & Help", scopes = { "global" }, keys = { "secondary-," }, mac = { "⌘," }, desktop = { "Ctrl+," } },
	["window.minimize"] = { label = "Minimize", category = "Window & Help", scopes = { "global" }, keys = { "secondary-m" }, mac = { "⌘M" }, desktop = { "Ctrl+M" } },
	["help.shortcuts"] = { label = "Keyboard Shortcuts", category = "Window & Help", scopes = { "mail_list", "reader", "calendar" }, keys = { "?" }, mac = { "?" }, desktop = { "?" } },
}
-- END GENERATED KEYMAP

local function resolve_hint(id, mail, index)
	local idx = index or 1
	local entry = ACTIONS[id]
	local non_mac = mail and mail.platform and string.lower(mail.platform) ~= "macos"
	if non_mac and entry then
		return entry.desktop[idx] or ""
	end
	local km = mail and mail.keymap
	if km and km.all_hints and km.all_hints[id] then
		return km.all_hints[id][idx] or ""
	end
	if idx == 1 and km and km.hints and km.hints[id] then
		return km.hints[id]
	end
	if not entry then return "" end
	local list = if km and km.platform and string.lower(km.platform) ~= "macos" then entry.desktop else entry.mac
	return list[idx] or ""
end

local function build(props)
	props = props or {}
	if props.key then
		local entry = ACTIONS[props.key]
		if not entry then return nil end
		return entry.keys[props.index or 1]
	end
	if props.hint then
		return resolve_hint(props.hint, props.mail, props.index)
	end
	if props.tip and props.action then
		local h = resolve_hint(props.action, props.mail, props.index)
		return if h ~= "" then props.tip .. " · " .. h else props.tip
	end
	if props.all then
		local km = props.mail and props.mail.keymap
		if km and km.actions then return km.actions end
		local list = {}
		for id, entry in ACTIONS do
			table.insert(list, { id = id, label = entry.label, category = entry.category, scopes = entry.scopes, keys = entry.keys, hints = entry.mac })
		end
		return list
	end
	return ui.column { padding = "normal", gap = "small",
		ui.text { "Moonmail Keymap", weight = "semibold" },
		ui.text { "Single source of truth synced with moonmail-core/src/keymap.rs.", tone = "muted", size = "small" },
	}
end

return component {
	title = "Keymap",
	example = {},
	build = build,
}
