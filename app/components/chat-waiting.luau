-- What waits on the user above an agent's composer: the agent's plan
-- (folded to "Plan 2/5 · current item"), its permission questions one at a
-- time with the agent's options, questions with choices in full, guests' prompts to
-- allow or deny, and the prompts queued behind the running turn: each can
-- be taken back or sent now (steered into the turn when the agent can),
-- and those held after a Stop wait for one or the other.
--
-- It draws parts of `app.chat`'s view, and its buttons send their messages
-- to the module that draws it: `{ answer = permission, option }`,
-- `{ answer_question = permission, answers }` (from `chat-question`),
-- `{ unqueue = id }`, `{ send_now = id }`, `{ fold = "request-<permission>" }`
-- (show what it asks whole, or short again), `plan_toggle`, and what turns
-- the asking off in this chat, as `chat-controls` sends it.

type Props = {
	view: any,
	agent: string?,
	chat: string?,
	plan_open: boolean?,
	plan_toggle: any,
	whole: { [string]: boolean }?,
}

local chat_bypass: any = use "chat-bypass" {}
local chat_question = use "chat-question"

-- An answer longer than this wraps in a line of its own: a button keeps to
-- one line, which a narrow chat cuts, and it says what is being allowed.
local LONG_ANSWER = 40

-- What a request is about is shown in full up to this many bytes, else its
-- beginning and its end, and it can be allowed only once shown whole: what
-- the middle does matters as much.
local SHORT = 200
local HEAD, TAIL = 120, 60

local function shorten(text: string): string
	-- Between words, where there is a space near enough.
	local head = string.find(string.sub(text, HEAD, HEAD + 20), "%s")
	local tail = string.find(string.sub(text, #text - TAIL, #text - TAIL + 20), "%s")
	if head and tail then
		return `{string.sub(text, 1, HEAD + head - 2)} … {string.sub(text, #text - TAIL + tail)}`
	end
	-- Else anywhere but within a character: the bytes after its first are
	-- 0x80 to 0xBF.
	local first, last = HEAD, #text - TAIL + 1
	while first > 1 and string.find(string.sub(text, first + 1, first + 1), "[\128-\191]") do
		first -= 1
	end
	while last < #text and string.find(string.sub(text, last, last), "[\128-\191]") do
		last += 1
	end
	return `{string.sub(text, 1, first)} … {string.sub(text, last)}`
end

-- What a request asks: a heading, and the command or the call under it when
-- it says more. Agents title a command by itself, in backticks.
local function asked(permission: any, agent: string?): (string, string?)
	local title = permission.title or ""
	local tool = permission.tool
	-- The call's own title, cut where it is long, may only say it again.
	local same = tool == nil or tool == title or string.sub(title, 1, #tool - 3) == string.gsub(tool, "…$", "")
	local command, rest = string.match(title, "^`(.+)`(.*)$")
	if command then
		local whole = command .. (rest or "")
		return "Run this command?", if same or tool == command then whole else `{whole}\n{tool}`
	end
	if same then
		if #title > SHORT then
			return "Allow this?", title
		end
		return title, nil
	end
	-- Lumen route approvals use the disclosure's first line as the tool
	-- preview. Leave the full disclosure in the heading, even when long.
	if agent == "moltis" and #tool <= SHORT and string.sub(title, 1, #tool + 1) == tool .. "\n" then
		return title, nil
	end
	return title, (string.gsub(tool, "^`(.+)`", "%1"))
end

-- "Yes, and don't ask again for <what>" as its answer and what it covers.
-- A narrow chat has no room for both on a button, and what it covers is
-- often the very thing the card's heading names.
local function scoped(name: string): (string, string?)
	local answer, covers = string.match(name, "^(.-don[’']t ask again) for (.+)$")
	return answer or name, covers
end

-- An icon on the first line of text that wraps in the width left: straight
-- in a row, text takes its whole length on one line and leaves the card.
local function marked(icon: any, text: any): any
	return ui.row {
		gap = "small",
		align = "start",
		shrink = false,
		ui.row { class = "chat-waiting-mark", icon },
		ui.column { grow = true, text },
	}
end

local function plan_strip(plan: any, props: Props): any
	if plan == nil or plan.total == 0 then
		return nil
	end
	local open = props.plan_open == true
	local items: { any } = {}
	if open then
		for _, item in plan.items do
			local icon = if item.status == "done" then "circle-check" elseif item.status == "running" then "circle-dot" else "circle"
			table.insert(
				items,
				marked(
					ui.icon { name = icon :: any, size = "small", class = "chat-waiting-plan-" .. item.status },
					ui.text { item.text, size = "small", strike = item.status == "done", wrap = true }
				)
			)
		end
	end
	return ui.column {
		class = "chat-waiting-plan",
		gap = "small",
		shrink = false,
		ui.row {
			gap = "small",
			align = "center",
			msg = props.plan_toggle,
			ui.icon { name = if open then "chevron-down" else "list-checks", size = "small" },
			ui.text { `Plan {plan.done}/{plan.total}`, size = "small", weight = "medium" },
			not open and plan.current and ui.text { plan.current, size = "small", tone = "muted", truncate = true },
		},
		table.unpack(items),
	}
end

-- `more` is how many questions come after this one.
local function permission_card(permission: any, more: number, props: Props): any
	if permission.question then
		return chat_question { id = `q-{props.chat or "chat"}-{permission.id}`, permission = permission }
	end
	local guest = permission.guest
	local heading, detail = asked(permission, props.agent)
	local key = `request-{permission.id}`
	local whole = props.whole ~= nil and props.whole[key] == true
	local cut = not guest and detail ~= nil and #detail > SHORT
	local incomplete = permission.truncated == true
	local unseen = incomplete or (cut and not whole)
	local disclosure: { Element } = {}
	for _, line in permission.disclosure or {} do
		table.insert(disclosure, ui.text { line, size = "small", wrap = true })
	end
	local offered = chat_bypass.beside(props.view, permission)
	-- The short answers share a row; a long one takes a line of its own.
	local buttons: { any } = {}
	local long: { any } = {}
	if unseen and not incomplete then
		table.insert(buttons, ui.button { "Show all of it", small = true, variant = "primary", msg = { fold = key }, tooltip = "It can be allowed once all of it shows" })
	end
	for _, option in permission.options or {} do
		if unseen and not string.find(option.kind or "", "^reject") then
			continue
		end
		local msg = { answer = permission.id, option = option.id, offered = offered ~= nil or nil }
		local label, covers = scoped(option.name)
		if covers == permission.title or covers == heading then
			covers = nil
		end
		if covers or #label > LONG_ANSWER then
			table.insert(long, ui.column {
				class = "chat-waiting-answer",
				self_align = "stretch",
				shrink = false,
				gap = "none",
				msg = msg,
				ui.text { label, size = "small", wrap = true },
				covers and ui.text { `for {covers}`, size = "small", tone = "muted", wrap = true },
			})
		else
			table.insert(buttons, ui.button {
				label,
				tooltip = if label ~= option.name then option.name else nil,
				small = true,
				variant = if option.kind == "allow_once" then "primary" elseif option.allows then "outline" else "ghost",
				msg = msg,
			})
		end
	end
	-- It allows this one too, so only once all of it shows.
	local bypass = if unseen then nil else offered
	local skip = bypass and ui.button {
		"Bypass permissions in this chat",
		icon = "zap",
		small = true,
		variant = "ghost",
		msg = bypass.msg,
		tooltip = `{if bypass.name then `Switches to {bypass.name}` else "Turns on auto-accept"}: allows this and all that follows without asking\nOnly here, and you can turn it back under the message box`,
	}
	if skip and #long == 0 then
		table.insert(buttons, ui.spacer())
		table.insert(buttons, skip)
	end
	return ui.column {
		class = "chat-waiting-permission",
		gap = "small",
		shrink = false,
		marked(
			ui.icon { name = if guest then "user" else "shield", size = "small", class = "chat-waiting-permission-icon" },
			ui.text {
				if guest then `{guest}, a guest, asks to send` else heading,
				weight = "medium",
				wrap = true,
			}
		),
		#disclosure > 0 and ui.column { gap = "small", shrink = false, table.unpack(disclosure) },
		incomplete and ui.text { "This request is incomplete. Only rejection is available.", tone = "danger", wrap = true },
		guest and permission.guest_text and ui.text { permission.guest_text, size = "small", wrap = true, class = "chat-waiting-guest" },
		not guest and detail and ui.text {
			if unseen then shorten(detail) else detail,
			size = "small",
			class = "chat-waiting-permission-tool",
			wrap = true,
		},
		cut and whole and ui.row {
			class = "chat-waiting-more",
			hug = true,
			gap = "small",
			align = "center",
			shrink = false,
			msg = { fold = key },
			ui.icon { name = "chevron-up", size = "small" },
			ui.text { "Show less", size = "small" },
		},
		ui.row { gap = "small", wrap = true, shrink = false, table.unpack(buttons) },
		#long > 0 and ui.column { gap = "small", shrink = false, table.unpack(long) },
		-- Beside a long answer's line it would read as part of it.
		#long > 0 and skip and ui.row { shrink = false, skip },
		more > 0 and ui.text { `{more} more after this`, size = "small", tone = "muted" },
	}
end

local function queued_row(queued: any, view: any): any
	local working = view.status == "working"
	local label: string? = nil
	if queued.steered then
		label = "Steering"
	elseif queued.held then
		label = "Held"
	end
	-- Into the running turn when the agent steers; else the turn stops
	-- and this goes in its place. Held prompts wait for it.
	local now = (working or queued.held) and not queued.steered and ui.button {
		icon = if view.can_steer and working then "arrow-right" else "arrow-up",
		small = true,
		variant = "ghost",
		tooltip = if view.can_steer and working then "Steer it into this turn" elseif working then "Stop the turn and send this now" else "Send it now",
		msg = { send_now = queued.id },
	}
	return ui.row {
		key = queued.id,
		class = "chat-waiting-queued",
		state = if queued.held then "held" else nil,
		gap = "small",
		align = "center",
		shrink = false,
		ui.icon { name = if queued.steered then "arrow-right" else "clock", size = "small" },
		label and ui.text { label, size = "small", weight = "medium" },
		queued.guest and ui.text { queued.guest, size = "small", tone = "muted" },
		ui.column { grow = true, ui.text { queued.text, size = "small", truncate = true } },
		now,
		not queued.steered and ui.button { icon = "close", small = true, variant = "ghost", tooltip = "Take it back", msg = { unqueue = queued.id } },
	}
end

return component {
	title = "Chat Waiting",
	category = "Data",
	icon = "inbox",
	description = "What waits on the user above an agent's composer: its plan, permission questions with the agent's options, questions with choices, guests' prompts to allow, and queued prompts to take back, steer into the turn or send now.",
	when = "Between an agent conversation from `app.chat`'s view and its composer; `agent-chat` draws it already. For one run's question use `agent-run`; for a plain confirmation use `confirm`.",
	props = {
		["view"] = "the chat's view: its `plan`, `permissions`, `queue`, `status` and `can_steer`",
		["chat"] = "the chat's id, which keeps each question's instance its own",
		["plan_open"] = "the plan is listed item by item rather than folded",
		["plan_toggle"] = "message sent when the plan's line is clicked",
		["whole"] = "which long requests show whole, by `request-<permission id>`: the others show their beginning and end, with no button that allows them, and a click sends `{ fold = \"request-<permission id>\" }`",
	},
	styles = {
		[".chat-waiting"] = { gap = 8 },
		[".chat-waiting-permission"] = { border = true, border_color = "warning/50", background = "warning/8", radius = 12, padding = { 10, 12 } },
		[".chat-waiting-permission-icon"] = { color = "warning" },
		[".chat-waiting-permission-tool"] = { font = "mono", color = "muted-foreground" },
		[".chat-waiting-more"] = { color = "muted-foreground" },
		[".chat-waiting-more:hover"] = { color = "foreground" },
		[".chat-waiting-mark"] = { padding = { 5, 0, 0, 0 } },
		[".chat-waiting-answer"] = { background = "background", border = true, border_color = "border", radius = 8, padding = { 4, 10 } },
		[".chat-waiting-answer:hover"] = { background = "muted" },
		[".chat-waiting-guest"] = { background = "background", radius = 8, padding = { 6, 10 } },
		[".chat-waiting-queued"] = { background = "muted", radius = 8, padding = { 2, 4, 2, 10 }, color = "muted-foreground" },
		[".chat-waiting-queued:held"] = { color = "warning" },
		[".chat-waiting-plan"] = { border = true, border_color = "border", radius = 10, padding = { 6, 10 } },
		[".chat-waiting-plan-done"] = { color = "success" },
		[".chat-waiting-plan-running"] = { color = "accent" },
	},
	example = {
		chat = "example",
		plan_open = false,
		view = {
			status = "working",
			can_steer = true,
			plan = { done = 1, total = 3, current = "Write the tests", items = {} },
			permissions = {
				{
					id = 7,
					title = "Run a command?",
					tool = "rm -rf build",
					options = {
						{ id = "yes", name = "Allow", kind = "allow_once", allows = true },
						{ id = "no", name = "Reject", kind = "reject_once", allows = false },
					},
				},
			},
			queue = {
				{ id = "q1", text = "Also update the README", held = false, steered = false },
				{ id = "q2", text = "Use tabs, not spaces", held = false, steered = true },
			},
		},
	},

	build = function(props: Props)
		local view = props.view
		if view == nil then
			return nil
		end
		local children: { any } = {}
		local plan = plan_strip(view.plan, props)
		if plan then
			table.insert(children, plan)
		end
		-- One question at a time: a few at once fill a small chat.
		local permissions = view.permissions or {}
		if permissions[1] then
			table.insert(children, permission_card(permissions[1], #permissions - 1, props))
		end
		for _, queued in view.queue or {} do
			table.insert(children, queued_row(queued, view))
		end
		if #children == 0 then
			return nil
		end
		-- Where even that is too high, it scrolls and the composer stays whole.
		return ui.column { class = "chat-waiting", scroll = true, table.unpack(children) }
	end,
}
