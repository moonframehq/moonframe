-- A web page a person and an agent both use: a bar to go places and to pause
-- the agent, the page with the agent's pointer on it, and under it a row of
-- what the agent did, each with a picture of the page as it was then.
--
-- The page is a `ui.browser` with a profile of its own, which the mod works
-- for the agent with `app:page`. This only draws: the mod keeps the steps.

local icon_button = use "icon-button"

type Step = { label: string, icon: string?, picture: string?, busy: boolean?, failed: boolean? }

type Page = { url: string?, resume_url: string?, title: string?, loading: boolean?, back: boolean?, forward: boolean? }

type Props = {
	id: string?,
	url: string?,
	profile: string?,
	page: Page?,
	navigate: any,
	agent: string?,
	at: { x: number, y: number }?,
	paused: boolean?,
	pause: any,
	close: any,
	steps: { Step }?,
	event: string?,
}

local SHOT = 148 -- how wide a step's picture is

local function shot(step: Step, index: number, event: string?): any
	local now = step.busy == true
	return ui.column {
		key = `step-{index}`,
		class = "shared-page-step",
		width = SHOT,
		shrink = false,
		msg = if event and step.picture then { [event] = index } else nil,
		tooltip = step.label,
		ui.column {
			class = if now then { "shared-page-shot", "shared-page-now" } else "shared-page-shot",
			height = 62,
			justify = "center",
			align = "center",
			if step.picture
				then ui.image { step.picture, width = SHOT, height = 62, fit = "cover" }
				else ui.icon { step.icon or "globe", tone = "muted" },
		},
		ui.row {
			align = "center",
			style = { gap = 5 },
			if now
				then ui.icon { "loader-circle", size = "small", spin = true, tone = "accent" }
				else ui.icon { (if step.failed then "circle-alert" else step.icon or "globe") :: any, size = "small", tone = if step.failed then "warning" else "muted" },
			ui.text { step.label, size = "small", tone = if now then nil else "muted", truncate = true },
		},
	}
end

return component {
	title = "Shared Page",
	category = "Agents",
	icon = "globe",
	description = "A web page a person and an agent both use: an address bar, a button that pauses the agent, its pointer over the page, and a row of what it did with pictures.",
	when = "An agent works a page the person can see and use too (`app:page`). For a page only the person uses, use `browser`.",
	props = {
		["id"] = "the page, which `app:page` names as `browser`",
		["url"] = "address to load first; nil shows the bar over an empty page",
		["profile"] = "the name its sign-ins are kept under, apart from other pages'",
		["page"] = "the last `navigate` message",
		["navigate"] = "sent as the page goes somewhere; keep it and pass it as `page`",
		["agent"] = "what the pointer is called (default \"Agent\")",
		["at"] = "where the agent did its last thing, in the page: { x, y }",
		["paused"] = "the agent may not use the page now",
		["pause"] = "sent, with `paused`, by the button that pauses it or lets it go on; nil for no button",
		["close"] = "sent by ×; nil for none",
		["steps"] = "what the agent did, oldest first: { label, icon?, picture?, busy?, failed? }",
		["event"] = "key of the message a click on a step with a picture sends: { [event] = index }",
	},
	styles = {
		[".shared-page-bar"] = { padding = { 0, 8 }, gap = 4, border = "bottom", border_color = "border" },
		[".shared-page-address"] = { padding = { 2, 8 }, size = "small" },
		[".shared-page-steps"] = { gap = 14, padding = { 10, 16 }, border = "top", border_color = "border" },
		[".shared-page-step"] = { gap = 6 },
		[".shared-page-shot"] = { radius = 7, border = "all", border_color = "border", background = "secondary", clip = true },
		[".shared-page-now"] = { border_color = "accent" },
		[".shared-page-name"] = { background = "accent", color = "accent-foreground", radius = 999, padding = { 2, 8 }, size = "small", weight = "medium" },
	},
	example = {
		id = "example",
		pause = "pause",
		steps = {
			{ label = "Opened localhost:3000", icon = "globe" },
			{ label = "Typed in Email", icon = "text-cursor-input" },
			{ label = "Clicking Sign up", icon = "mouse-pointer-click", busy = true },
		},
	},
	usage = [[local shared_page = use "shared-page"

shared_page {
	id = "agent", url = state.url, profile = "agent", page = state.page, navigate = { navigated = true },
	paused = state.paused, pause = { pause = true }, steps = state.steps, at = state.at,
}
-- update: msg.navigated keeps msg as state.page; msg.pause sends `app:page`
-- { browser = "agent", act = "pause", paused = msg.paused }.]],

	build = function(props: Props)
		local id = props.id or "page"
		local page: Page = props.page or {}
		local steps: { Step } = props.steps or {}
		local function chrome(label: string, icon: string, command: string, disabled: boolean?): any
			return ui.button { icon = icon :: any, small = true, variant = "ghost", command = command :: any, browser = id, tooltip = label, disabled = disabled or props.url == nil }
		end
		local pause = props.pause
		if pause ~= nil then
			local asked: any = if type(pause) == "table" then table.clone(pause) else { msg = pause }
			asked.paused = not props.paused
			pause = asked
		end
		local at = props.at
		local shots: { any } = {}
		for index, step in steps do
			table.insert(shots, shot(step, index, props.event))
		end
		return ui.column {
			grow = true,
			gap = "none",
			ui.row {
				class = "shared-page-bar",
				height = 42,
				shrink = false,
				align = "center",
				chrome("Back", "arrow-left", "browser-back", page.back == false),
				chrome("Forward", "arrow-right", "browser-forward", page.forward == false),
				if page.loading then chrome("Stop", "x", "browser-stop") else chrome("Reload", "rotate-cw", "browser-reload"),
				if props.url
					then ui.input { id = `{id}-address`, class = "shared-page-address", grow = true, value = page.url or props.url, placeholder = "Search or enter an address", browser = id }
					else ui.spacer(),
				pause ~= nil and ui.button {
					if props.paused then "Let it go on" else "Pause agent",
					icon = if props.paused then "play" else "pause",
					small = true,
					variant = if props.paused then "primary" else nil,
					msg = pause,
				},
				props.close ~= nil and icon_button { icon = "x", size = "small", tooltip = "Close the page", msg = props.close },
			},
			ui.column {
				grow = true,
				gap = "none",
				if props.url then ui.browser { id = id, url = props.url, resume_url = page.resume_url, profile = props.profile, navigate = props.navigate } else ui.spacer(),
				at and ui.row {
					float = { left = at.x, top = at.y },
					gap = "none",
					align = "end",
					ui.icon { "mouse-pointer-2", tone = "accent" },
					ui.text { props.agent or "Agent", class = "shared-page-name" },
				},
			},
			#shots > 0 and ui.row { class = "shared-page-steps", height = 106, shrink = false, scroll = "x", scroll_end = #shots, align = "center", table.unpack(shots) },
		}
	end,
}
