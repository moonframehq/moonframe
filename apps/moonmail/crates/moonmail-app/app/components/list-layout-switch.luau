local keymap = use "keymap"

local function list_layout_switch(layout, effective_position, mail)
	local track_class = if layout == "mailmate" then "mail-layout-switch-mailmate" elseif layout == "moonmail" then "mail-layout-switch-moonmail" else "mail-layout-switch-mail"
	local btn_class = if layout == "mailmate" then "mail-layout-btn-mailmate" elseif layout == "moonmail" then "mail-layout-btn-moonmail" else "mail-layout-btn-mail"
	local track_h = if layout == "mailmate" then 28 elseif layout == "moonmail" then 30 else 32
	local btn_w = if layout == "mail" then 28 else 26
	local btn_h = if layout == "mailmate" then 22 else 24
	local icon_size = if layout == "mail" then 14 else 13
	local function segment(value, icon, tip)
		local active = effective_position == value
		return ui.row {
			width = btn_w, height = btn_h, shrink = false, align = "center", justify = "center",
			class = btn_class, selected = active, tooltip = tip,
			msg = { action = "list_position", value = value }, to = "provider:mail",
			ui.icon { name = icon, style = { font_size = icon_size, color = if active then "foreground" else "muted-foreground" } },
		}
	end
	return ui.row {
		height = track_h, shrink = false, align = "center", class = track_class,
		segment("left", "columns-2", keymap { tip = "Message list on left (beside reader)", action = "view.toggle_list_position", mail = mail }),
		segment("top", "rows-2", keymap { tip = "Message list on top (MailMate-style)", action = "view.toggle_list_position", mail = mail }),
	}
end

return component {
	example = {},
	title = "Message list position",
	build = function(props)
		return list_layout_switch(props.layout or "mail", props.position or "left", props.mail)
	end,
}
