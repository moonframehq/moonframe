-- Mockups for: publishing a Simple window to a link anyone can open.
-- Draw them with Simple's look: copy apps/simple/style.luau into an empty
-- folder DIR, then `moonframe --user DIR mockup render FILE`.
-- Static fixtures: nothing here publishes, and the addresses are made up.
local segmented = use "segmented"
local switch = use "switch"
local icon_button = use "icon-button"

local LINK = "simple.example/p/pi-roam-feedback"

local function small(text: string, tone: string?): any
	return ui.text { text, size = "small", tone = tone or "muted", wrap = true }
end
local function line(): any
	return ui.row { height = 1, shrink = false, style = { background = "border" } }
end
local function sheet(width: number, ...: any): any
	return ui.column {
		width = width, shrink = false,
		style = { gap = 12, background = "card", border = "all", border_color = "border", radius = 14, padding = 16, shadow = "0 8px 30px #0000001f" },
		...,
	}
end
local function field(label: string, value: string): any
	return ui.row { align = "center", gap = "small", shrink = false,
		ui.text { label, size = "small" }, ui.spacer(),
		ui.button { value, small = true, variant = "outline", msg = "x" },
	}
end
local function has(icon: string, text: string, tone: string?): any
	return ui.row { gap = "small", align = "start", shrink = false,
		ui.icon { name = icon, size = "small", tone = tone or "success" },
		ui.column { grow = true, ui.text { text, size = "small", wrap = true } },
	}
end
local function address(): any
	return ui.row { align = "center", gap = "small", shrink = false,
		style = { background = "secondary", radius = 8, padding = { 6, 6, 6, 10 } },
		ui.icon { name = "globe", size = "small", tone = "muted" },
		ui.column { grow = true, ui.text { LINK, size = "small", truncate = true } },
		ui.button { "Copy", small = true, variant = "primary", msg = "x" },
	}
end

-- The dashboard itself, small, with made-up posts.
local function post(who: string, words: string): any
	return ui.column { shrink = false, style = { gap = 4, padding = { 9, 11 }, radius = 9, background = "card", border = "all", border_color = "border" },
		ui.text { who, size = "small", weight = "medium" }, small(words) }
end
local function lane(title: string, count: string, ...: any): any
	return ui.column { grow = true, style = { gap = 8 },
		ui.row { gap = "small", ui.text { title, weight = "semibold" }, ui.text { count, tone = "muted" } }, ... }
end
local function board(): any
	return ui.column { style = { gap = 14 },
		ui.column { gap = "none",
			ui.text { "What people say about Pi Roam", size = "title", weight = "semibold" },
			small "Example posts",
		},
		ui.row { align = "start", style = { gap = 14 },
			lane("Built", "2", post("ana", "A theme with three palettes."), post("ben", "Tailscale access as a plugin.")),
			lane("Bugs", "1", post("chris", "A stopped terminal can't be dismissed.")),
			lane("Opinions", "1", post("dee", "The primitives are really well built.")),
		},
	}
end

-- A: in the share panel -----------------------------------------------------
local function in_share(): any
	return sheet(350,
		segmented { grow = true, small = true, selected = "web", options = { { id = "live", label = "Live link" }, { id = "web", label = "Web page" }, { id = "copy", label = "Copy" } } },
		ui.column { style = { gap = 2 },
			ui.text { "Publish this window", weight = "semibold" },
			small "A page anyone with the link can open. They don't need Simple.",
		},
		ui.column { style = { gap = 7 },
			has("check", "The window and what it shows"),
			has("x", "The chat, your files and your accounts", "muted"),
		},
		line(),
		field("Who can open it", "Anyone with the link"),
		field("Taken down after", "30 days"),
		switch { on = true, small = true, label = "Update it when the window changes", msg = "x" },
		ui.row { gap = "small", align = "center", small "You see it before it goes out.", ui.spacer(), ui.button { "Preview…", small = true, variant = "primary", msg = "x" } }
	)
end

-- B: look before it goes out -------------------------------------------------
local function preview(): any
	return ui.column { width = 760, shrink = false,
		style = { gap = 0, background = "background", border = "all", border_color = "border", radius = 14, shadow = "0 8px 30px #0000001f" },
		ui.row { align = "center", gap = "small", shrink = false, style = { padding = { 10, 14 }, border = "bottom", border_color = "border" },
			ui.text { "As others will see it", weight = "semibold" }, ui.spacer(),
			segmented { small = true, selected = "desktop", options = { { id = "desktop", icon = "monitor" }, { id = "phone", icon = "smartphone" } } },
			ui.button { "Cancel", small = true, variant = "ghost", msg = "x" },
			ui.button { "Publish", small = true, variant = "primary", msg = "x" },
		},
		ui.row { align = "stretch", style = { gap = 0 },
			ui.column { grow = true, style = { padding = 18, background = "secondary/40" }, board() },
			ui.column { width = 220, shrink = false, style = { padding = 16, gap = 12, border = "left", border_color = "border" },
				ui.text { "Before it goes out", size = "small", weight = "semibold" },
				has("check", "No keys or home paths found"),
				has("triangle-alert", "Shows 4 people's names", "warning"),
				has("info", "\u{201c}Open\u{201d} buttons work as web links", "muted"),
				has("info", "What visitors tick stays in their browser", "muted"),
			},
		},
	}
end

-- C: once it is out ----------------------------------------------------------
local function version(name: string, when: string, now: boolean?): any
	return ui.row { align = "center", gap = "small", shrink = false,
		ui.icon { name = if now then "circle-check" else "history", size = "small", tone = if now then "success" else "muted" },
		ui.column { grow = true, ui.text { name, size = "small", truncate = true } }, small(when),
		not now and ui.button { "Go back", small = true, variant = "ghost", msg = "x" },
	}
end
local function live(): any
	return ui.column { width = 620, shrink = false, style = { gap = 10 },
		ui.row { align = "center", gap = "small", shrink = false, style = { padding = { 6, 10 }, background = "card", border = "all", border_color = "border", radius = 10 },
			ui.text { "Pi Roam feedback", weight = "semibold" },
			ui.row { align = "center", style = { gap = 5, padding = { 3, 8 }, radius = 99, background = "success/15" },
				ui.icon { name = "globe", size = "small", tone = "success" }, ui.text { "Published", size = "small", tone = "success" } },
			ui.spacer(), icon_button { icon = "share", size = "small", active = true, msg = "x" },
		},
		ui.row { ui.spacer(), sheet(370,
			ui.row { align = "center", ui.text { "Published", weight = "semibold" }, ui.spacer(), small "Updated 12 min ago" },
			address(),
			switch { on = true, small = true, label = "Update it when the window changes", msg = "x" },
			line(),
			version("19 new posts", "20:00", true),
			version("7 new posts", "19:00"),
			version("Added the chart", "18:24"),
			line(),
			ui.row { align = "center", small "Taken down on 25 January", ui.spacer(), ui.button { "Take Down", small = true, variant = "ghost", msg = "x" } }
		) },
	}
end

-- D: what a visitor gets -----------------------------------------------------
local function visitor(): any
	return ui.column { width = 760, shrink = false, style = { gap = 0, background = "background", border = "all", border_color = "border", radius = 14 },
		ui.row { align = "center", gap = "small", shrink = false, style = { padding = { 8, 12 }, border = "bottom", border_color = "border" },
			ui.icon { name = "lock", size = "small", tone = "muted" }, small(LINK) },
		ui.column { style = { padding = 22 }, board() },
		ui.row { align = "center", gap = "small", shrink = false, style = { padding = { 10, 16 }, border = "top", border_color = "border" },
			small "Made in Simple · updated 20:00", ui.spacer(),
			ui.button { "Report", small = true, variant = "ghost", msg = "x" },
			ui.button { "Open a copy in Simple", small = true, variant = "outline", msg = "x" },
		},
	}
end

return {
	ask = "publish a Simple window to a link",
	width = 820,
	variants = {
		{ name = "Share panel", width = 400, note = "Publishing is a third way to share, beside the live link and the copy.", body = in_share() },
		{ name = "Preview first", note = "You see the page and what it gives away before it goes out.", body = preview() },
		{ name = "Published", width = 670, note = "The link, updates by itself, earlier versions and taking it down.", body = live() },
		{ name = "Visitor's page", note = "What someone without Simple sees.", body = visitor() },
	},
}
