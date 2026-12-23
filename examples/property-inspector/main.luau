-- A trusted reviewer in a separate Moonframe process. No timers or polling.
local function hint(label: string)
	return ui.text { label, size = "small", tone = "muted" }
end

local function section(label: string)
	return ui.text { label, weight = "semibold", tone = "accent" }
end

local function dimensions(rect: any)
	return string.format("%.1f × %.1f at %.1f, %.1f", rect[3], rect[4], rect[1], rect[2])
end

local function declaration(d: any)
	if d.kind == "button" then
		return hint(if d.disabled then "Button · disabled" elseif d.small then "Button · small" else "Button · regular")
	elseif d.kind == "item" then
		return hint(if d.selected then "Item · selected" else "Item · unselected")
	elseif d.grow == nil then
		return hint("No stack properties available")
	end
	return hint(`{d.kind}   ·   Width {d.width or "auto"}   ·   Height {d.height or "auto"}   ·   Grow {if d.grow then "on" else "off"}`)
end

local function sample(title: string, values: any)
	return ui.column {
		gap = "small", grow = true,
		hint(title),
		ui.row {
			padding = values.padding or "none", surface = "secondary",
			ui.text { "Aa   Field notes", weight = values.label_weight },
		},
	}
end

return mod {
	window = { size = { width = 640, height = 720 } },
	init = function()
		return {}
	end,
	update = function(state, msg)
		if type(msg) == "table" and msg.op then
			return state, { { to = "provider:reviewer", msg = msg } }
		end
	end,
	view = function(_, app)
		local r: any = (app :: any).reviewer or {}
		local s = r.sheet or {}
		local d = s.declared
		local m = s.measured
		local p = r.preview
		local function button(label: string, op: string, primary: boolean)
			return ui.button {
				label, variant = if primary then "primary" else "outline",
				msg = { op = op, screen = r.screen },
			}
		end
		local rows: { Element } = {}
		if d and d.grow ~= nil then
			for _, field in { { "label_weight", "Label weight" }, { "padding", "Padding" }, { "gap", "Gap" } } do
				local key, label = field[1], field[2]
				local control = nil
				for _, choice in s.choices or {} do
					if choice.property == key and not p then
						control = button(if choice.undo then "Undo · " .. choice.detail else choice.detail, key, false)
					end
				end
				table.insert(rows, ui.row {
					align = "center", height = 36,
					ui.column { width = 112, ui.text { label } },
					hint(d[key] or "Unset"), ui.spacer(), control,
				})
			end
		end
		return ui.column {
			grow = true, scroll = true, padding = "large", gap = "large",
			ui.row {
				align = "center", ui.text { "Inspector", size = "title", weight = "semibold" }, ui.spacer(),
				if r.screen and not p then button("Read selection", "read", true) else nil,
			},
			if r.status and r.status ~= "" then hint(r.status) else nil,
			if s.state then hint("Last review · " .. s.state) else nil,
			if m then ui.column {
				gap = "small", padding = "normal", surface = "sidebar",
				section("Measured hit · " .. m.renderer),
				ui.text { "Bounds   " .. dimensions(m.bounds) },
				hint("Visible   " .. dimensions(m.visible) .. (if m.occluded then " · covered" elseif m.clipped then " · clipped" else "")),
			} else nil,
			if d then ui.column {
				gap = "small", section("Declared control"),
				ui.text { `{s.owner}  /  {s.action}  /  {s.id}`, truncate = true },
				declaration(d),
				table.unpack(rows),
			} else nil,
			if s.reason then hint(s.reason) else nil,
			if p then ui.column {
				gap = "normal",
				section((if p.property == "padding" then "Padding" else "Label weight") .. " · " .. p.detail),
				ui.row { gap = "normal", align = "start", sample("Current", d), sample("Checked", p.sample) },
				hint("Sample text · approval writes the reviewed source change."),
				ui.row {
					ui.spacer(), button("Reject", "reject", false),
					button(if p.undo then "Approve undo" else "Approve change", "approve", true),
				},
			} elseif s.choices and #s.choices > 0 then hint("Choose a property to preview. Nothing is saved yet.") else nil,
		}
	end,
}
