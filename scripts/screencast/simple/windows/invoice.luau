local stepper = use "stepper"

local INK, SOFT, LINE = "#1d1d22", "#75757f", "#dedee4"
local WORK = {
	{ id = "plan", name = "Garden plan", note = "Two drawings, one round of changes", rate = 85 },
	{ id = "plants", name = "Planting", note = "Beds along the south wall", rate = 60 },
	{ id = "path", name = "Gravel path", note = "Laying and edging", rate = 60 },
}

local function money(amount)
	local thousands = amount // 1000
	return if thousands > 0 then string.format("$%d,%03d.00", thousands, amount % 1000) else string.format("$%d.00", amount)
end

local function ink(text, extra)
	local props = extra or {}
	props[1] = text
	props.style = { color = if props.soft then SOFT else INK }
	props.soft = nil
	return ui.text(props)
end

return mod {
	tab = { title = "Invoice", icon = "receipt-text", props = { chat = "right", width = 360 } },
	agents = true,
	init = function(previous)
		local state = previous or {}
		state.hours = state.hours or { plan = 6, plants = 11, path = 8 }
		return state
	end,
	update = function(state, msg)
		if type(msg) == "table" and msg.work and msg.step then
			state.hours[msg.work] = math.clamp(state.hours[msg.work] + msg.step, 0, 99)
		end
	end,
	view = function(state)
		local total = 0
		local rows = { style = { gap = 0 } }
		for _, work in WORK do
			local hours = state.hours[work.id]
			total += hours * work.rate
			table.insert(rows, ui.row { align = "center", style = { padding = { 16, 0 }, border = "bottom", border_color = LINE },
				ui.column { grow = true, style = { gap = 3 }, ink(work.name, { weight = "semibold" }), ink(work.note, { size = "small", soft = true }) },
				ui.row { width = 100, justify = "end", ink(`{hours} h × ${work.rate}`, { soft = true }) },
				ui.row { width = 110, justify = "end", ink(money(hours * work.rate), { weight = "semibold" }) } })
		end
		local hours = { align = "center", justify = "center", style = { gap = 26 } }
		for _, work in WORK do
			table.insert(hours, ui.row { align = "center", style = { gap = 10 }, ui.text { work.name, size = "small", tone = "muted" },
				stepper { value = state.hours[work.id], unit = " h", min = 0, max = 99, 
					decrement = { work = work.id, step = -1 }, increment = { work = work.id, step = 1 } } })
		end
		return ui.column { grow = true, align = "center", justify = "center", style = { padding = 24, gap = 22, background = "#2b3a34" },
			ui.column { width = 620, style = { padding = 40, gap = 30, background = "#ffffff", radius = 6, shadow = "large" },
				ui.row {
					ui.column { style = { gap = 4 }, ink("Invoice 014", { size = "headline", weight = "semibold" }), ink("December 24, due January 23", { soft = true }) },
					ui.spacer(),
					ui.column { align = "end", style = { gap = 4 }, ink("Fern & Field", { weight = "semibold" }), ink("Garden design", { size = "small", soft = true }) } },
				ui.column { style = { gap = 4 }, ink("For", { size = "small", soft = true }), ink("The Harbor Street Library", { weight = "semibold" }) },
				ui.column(rows),
				ui.row { align = "center", ink("Total", { size = "title", weight = "semibold" }), ui.spacer(),
					ui.text { money(total), size = "headline", weight = "semibold", style = { color = "#1f7a4d" } } } },
			ui.row(hours),
		}
	end,
}
