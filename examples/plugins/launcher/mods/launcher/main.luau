-- No state restoration, agent commands or shared publications. Keep app
-- names, the draft and launch handles in the guarded activity's own VM.
local PROVIDER, CHORD = "provider:launcher_apps", "ctrl-shift-space"
local PAGE = 8
local draft = ""
local page: any = nil
local answer: string? = nil
local problem: string? = nil
local notice: string? = nil
local pending: string? = nil
local request = math.random(1, 0x7fffffff)

-- Host and provider replies also reach a guarded mod. Only controls drawn
-- for this page know its key. Never treat a naked "enter" as a gesture.
local function key(): string
	return string.format("%08x%08x", math.random(0, 0x7fffffff), math.random(0, 0x7fffffff))
end
local gesture, shortcut = key(), key()

type State = {
	controls: string,
	picked: number,
	focus: boolean,
	hotkey: boolean,
	covered: boolean?,
	hidden: boolean?,
}

-- A small arithmetic grammar. It never evaluates code or calls a provider.
-- The second result distinguishes a malformed sum from an app name.
local function calculate(text: string): (string?, boolean)
	local source = string.gsub(text, "^%s*", "")
	local explicit = string.sub(source, 1, 1) == "="
	if explicit then
		source = string.sub(source, 2)
	end
	source = string.gsub(string.gsub(string.gsub(source, "×", "*"), "÷", "/"), "−", "-")
	if not explicit and (string.find(source, "[^%d%s%.%+%-%*/%^%%()]") or not string.find(source, "[%+%-%*/%^%%()]")) then
		return nil, false
	end
	local at = 1
	local function peek(): string
		at = string.find(source, "%S", at) or (#source + 1)
		return string.sub(source, at, at)
	end
	local precedence: { [string]: number } = { ["+"] = 1, ["-"] = 1, ["*"] = 2, ["/"] = 2, ["^"] = 3 }
	local function parse(minimum: number, depth: number): number?
		if depth > 32 then
			return nil
		end
		local first = peek()
		local n: number? = nil
		if first == "(" then
			at += 1
			n = parse(1, depth + 1)
			if peek() ~= ")" then
				return nil
			end
			at += 1
		elseif first == "-" or first == "+" then
			at += 1
			n = parse(3, depth + 1)
			if n and first == "-" then
				n = -n
			end
		else
			local digits = string.match(string.sub(source, at), "^([%d%.]+)")
			if not digits then
				return nil
			end
			at += #digits
			n = tonumber(digits)
		end
		if not n then
			return nil
		end
		if peek() == "%" then
			n /= 100
			at += 1
		end
		while true do
			if n ~= n or math.abs(n) == math.huge then
				return nil
			end
			local op = peek()
			local level = precedence[op]
			if not level or level < minimum then
				return n
			end
			at += 1
			local rhs = parse(if op == "^" then level else level + 1, depth + 1)
			if not rhs or (op == "/" and rhs == 0) then
				return nil
			end
			if op == "+" then
				n += rhs
			elseif op == "-" then
				n -= rhs
			elseif op == "*" then
				n *= rhs
			elseif op == "/" then
				n /= rhs
			else
				n = n ^ rhs
			end
		end
	end
	local value = parse(1, 0)
	if value and peek() == "" then
		return string.format("%.12g", value + 0), true
	end
	return nil, true
end

local function ask(state: State, msg: any): (State, { any })
	request = (request + 1) % 0x80000000
	msg.request = request
	pending, page, gesture, state.picked = msg.action, nil, key(), 1
	return state, { { to = PROVIDER, msg = msg } }
end

local function search(state: State, offset: number, refresh: boolean): (State, { any }?)
	pending, page, answer, problem, gesture = nil, nil, nil, nil, key()
	if #draft > 256 then
		problem = "Use a shorter search or calculation."
		return state, nil
	end
	local result, arithmetic = calculate(draft)
	if arithmetic then
		answer = result
		if not result then
			problem = "Check the expression and any division by zero."
		end
		return state, nil
	end
	return ask(state, { action = "search", text = draft, offset = offset, refresh = refresh })
end

local function update(state: State, msg: any, props: any): (State, { any }?)
	if type(msg) ~= "table" then
		return state, nil
	end
	if msg.topic == "app/turned-on" then
		return state, { { to = "app:show", msg = { text = "Type an app name or a calculation in Launcher." } } }
	elseif not (props and props.shown) then
		return state, nil
	elseif msg.topic == "app/window" then
		state.hidden = msg.value.hidden
	elseif msg.topic == "simple/app-chat-shown" and type(msg.value) == "table" and msg.value.app == "launcher" then
		state.covered = msg.value.show == "full"
	elseif msg.summon == shortcut and state.hotkey then
		state.focus = not state.focus
		return state, { { to = "app:command", msg = "activate" } }
	end
	if state.hidden or state.covered then
		page, pending, answer, draft, problem, notice, gesture = nil, nil, nil, "", nil, nil, key()
		return state, nil
	end
	if msg.topic then
		return state, nil
	end
	if pending and msg.request == request then
		local action = pending
		pending = nil
		if type(msg.problem) == "string" then
			problem = msg.problem
		elseif action == "search" and type(msg.rows) == "table" then
			page = msg
		elseif action == "launch" and msg.opened then
			notice, draft = `Opened {msg.opened}`, ""
			return search(state, 0, false)
		elseif (action == "pin" and msg.changed) or (action == "clear" and msg.cleared) then
			notice = if msg.cleared then "Recents cleared" else "Shortcuts updated"
			return search(state, 0, false)
		end
		return state, nil
	end
	if msg.toggle == shortcut then
		shortcut = key()
		state.hotkey = not state.hotkey
		local change = if state.hotkey then { keys = CHORD, msg = { summon = shortcut } } else { keys = CHORD, release = true }
		return state, { { to = "app:hotkey", msg = change } }
	end
	-- An unrelated provider cannot steer selection or ask for a scan.
	if msg.controls ~= state.controls and msg.gesture ~= gesture then
		return state, nil
	end
	if msg.edit and type(msg.value) == "string" then
		draft, notice = msg.value, nil
		return search(state, 0, false)
	elseif msg.escape or msg.browse then
		draft, notice = "", nil
		return search(state, 0, msg.refresh == true)
	elseif (msg.step == 1 or msg.step == -1) and page and #page.rows > 0 then
		state.picked = (state.picked - 1 + msg.step) % #page.rows + 1
		return state, nil
	elseif (msg.turn == 1 or msg.turn == -1) and page then
		local offset = page.offset + msg.turn * PAGE
		if offset >= 0 and offset < page.total then
			return search(state, offset, false)
		end
	end
	if msg.gesture ~= gesture or (msg.value ~= nil and msg.value ~= draft) then
		return state, nil
	end
	if msg.use and answer then
		draft, answer, gesture = answer, nil, key()
		return state, nil
	end
	if not page or pending then
		return state, nil
	end
	if msg.clear and page.has_recent then
		return ask(state, { action = "clear" })
	end
	local row = page.rows[msg.at or state.picked]
	if row and (msg.open or msg.pin) and row.token == msg.token then
		return ask(state, { action = if msg.pin then "pin" else "launch", token = row.token })
	end
	return state, nil
end

local function open(at: number): any
	local row = page and page.rows[at]
	return { gesture = gesture, open = true, at = at, token = row and row.token }
end

local function results(state: State, mac: boolean): Element
	local items: { Element } = {}
	for i, row in page.rows do
		local selected = state.picked == i
		table.insert(items, ui.row {
			key = `app{i}`, align = "center", gap = "small", shrink = false,
			ui.row {
				grow = true, class = "launcher-row", selected = selected, msg = open(i), align = "center", tooltip = `Open {row.name}`,
				ui.icon { name = if row.pinned then "pin" elseif row.recent then "history" else "app-window", tone = if selected then "accent" else "muted" },
				ui.text { row.name, weight = if selected then "semibold" else "normal", truncate = true },
				ui.spacer(),
				row.recent and ui.text { "Recent", tone = "muted", size = "small" },
				ui.text { if mac then `⌘{i}` else `Ctrl {i}`, tone = "muted", size = "small" },
			},
			ui.button { if row.pinned then "Unpin" else "Pin", variant = "ghost", small = true,
				tooltip = if row.pinned then "Remove shortcut" else "Pin to the top of the empty search",
				msg = { gesture = gesture, pin = true, token = row.token, at = i } },
		})
	end
	if #items == 0 then
		return ui.column {
			grow = true, align = "center", justify = "center", gap = "small",
			ui.text { if draft == "" then "No installed apps found" else "No matching apps", weight = "semibold" },
			ui.text { "Try initials or part of a name.", tone = "muted" },
		}
	end
	return ui.column {
		grow = true, gap = "small",
		ui.row {
			align = "center", wrap = true,
			ui.text { `{page.offset + 1}–{page.offset + #items} of {page.total} apps`, tone = "muted", size = "small" },
			ui.spacer(),
			page.has_recent and ui.button { "Clear recents", variant = "ghost", small = true, msg = { gesture = gesture, clear = true } },
			page.total > PAGE and ui.button { "Previous", variant = "ghost", small = true, disabled = page.offset == 0, msg = { controls = state.controls, turn = -1 } },
			page.total > PAGE and ui.button { "Next", variant = "ghost", small = true, disabled = page.offset + PAGE >= page.total, msg = { controls = state.controls, turn = 1 } },
		},
		ui.column { grow = true, scroll = "y", scroll_to = `app{state.picked}`, gap = "none", table.unpack(items) },
		ui.row { align = "center", wrap = true,
			ui.text { "↑ ↓  Select     Return  Open     Esc  Clear", tone = "muted", size = "small" },
			ui.spacer(),
			ui.button { "Open", variant = "primary", small = true, msg = open(state.picked) },
		},
	}
end

local function body(state: State, mac: boolean): Element
	if page then
		return results(state, mac)
	end
	if answer then
		return ui.column {
			grow = true, align = "center", justify = "center", gap = "normal",
			ui.icon { name = "calculator", tone = "accent", size = "large" },
			ui.text { answer, size = "large", weight = "semibold" },
			ui.row { wrap = true,
				ui.button { "Use result", variant = "primary", msg = { gesture = gesture, use = true } },
				ui.button { "Copy result", variant = "outline", copy = answer },
			},
		}
	end
	local title = if pending == "launch" then "Opening…" elseif pending then "Finding apps…" else "Find an app or do a calculation"
	return ui.column {
		grow = true, align = "center", justify = "center", gap = "normal",
		ui.icon { name = "command", tone = "accent", size = "large" },
		ui.text { title, weight = "semibold", wrap = true },
		not pending and ui.text { "Try an app’s initials or type (48 + 12) × 1.5", tone = "muted", wrap = true },
		not pending and ui.button { "Browse installed apps", icon = "app-window", variant = "outline", msg = { controls = state.controls, browse = true } },
	}
end

return mod<<State>> {
	region = "activity",
	tab = { title = "Launcher", icon = "command" },
	guarded = true,
	saved = false,
	subscribe = { "app/turned-on", "app/window", "simple/app-chat-shown" },
	styles = {
		[".launcher-row"] = { padding = { 10, 12 }, gap = 10, radius = 8 },
		[".launcher-row:hover"] = { background = "list-hover" },
		[".launcher-row:selected"] = { background = "accent/12" },
	},
	init = function(): State
		return { controls = key(), picked = 1, focus = false, hotkey = false }
	end,
	update = update,
	view = function(state: State, app)
		local keys: { [string]: any } = {
			up = { controls = state.controls, step = -1 }, down = { controls = state.controls, step = 1 }, escape = { controls = state.controls, escape = true },
			pageup = { controls = state.controls, turn = -1 }, pagedown = { controls = state.controls, turn = 1 },
		}
		if page then
			for i = 1, #page.rows do
				keys[`secondary-{i}`] = open(i)
			end
		end
		local status = state.hotkey and app.hotkeys and app.hotkeys[CHORD]
		local hint = if status == "claimed" then "Enabled" elseif status == "taken" then "In use"
			elseif status == "unsupported" then "Unsupported" elseif state.hotkey then "Requested" else nil
		return ui.column {
			grow = true, gap = "normal", padding = "large",
			ui.row { align = "center", wrap = true,
				ui.icon { name = "command", tone = "accent" },
				ui.text { "Launcher", weight = "semibold" },
				ui.spacer(),
				ui.button { "Refresh", icon = "rotate-cw", small = true, variant = "ghost", msg = { controls = state.controls, browse = true, refresh = true } },
			},
			ui.row { align = "center",
				ui.icon { name = "search", tone = "muted" },
				ui.input {
					id = if state.focus then "again" else "search", grow = true, focus = true, value = draft,
					placeholder = "Search apps or calculate…", change = { controls = state.controls, edit = true }, keys = keys,
					submit = if answer then { gesture = gesture, use = true } else open(state.picked),
				},
			},
			problem and ui.text { problem, tone = "warning", wrap = true },
			notice and ui.text { notice, tone = "muted", size = "small", truncate = true },
			body(state, app.window.platform == "macos"),
			app.capabilities and app.capabilities.hotkey and ui.row {
				align = "center", wrap = true,
				ui.button { if state.hotkey then "Disable global shortcut" else "Enable global shortcut", variant = "ghost", small = true,
					msg = { toggle = shortcut }, tooltip = "Bring Simple forward while Launcher is open" },
				ui.text { "Ctrl Shift Space", size = "small", tone = "muted" },
				hint and ui.text { hint, size = "small", tone = "muted" },
			},
		}
	end,
}
