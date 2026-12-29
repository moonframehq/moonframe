-- Mockups for Simple's update pill, at the top of the window.
-- Draw with Simple's look (copy apps/simple/style.luau and components into
-- an empty folder DIR):
--   moonframe --user DIR mockup render design/simple-update-pill/mockups.luau
-- The notes, sizes and chat counts are examples.
local icon_button = use "icon-button"

local W = 960

local function dot(color: string): any
	return ui.row { width = 12, height = 12, shrink = false, style = { background = color, radius = 999 } }
end

local function small(text: string, tone: any): any
	return ui.text { text, size = "small", tone = tone }
end

local function round(...: any): any
	return ui.row {
		height = 28, shrink = false, align = "center",
		style = { gap = 8, padding = { 0, 4, 0, 11 }, radius = 999, background = "background", border = "all", border_color = "accent/40" },
		...,
	}
end

local function action(label: string): any
	return ui.row {
		height = 20, shrink = false, align = "center",
		style = { padding = { 0, 10 }, radius = 999, background = "accent" },
		ui.text { label, size = "small", weight = "medium", style = { color = "accent-foreground" } },
	}
end

local function close(): any
	return ui.row { width = 20, height = 20, shrink = false, align = "center", justify = "center", ui.icon { name = "x", size = 12, tone = "muted" } }
end

local function glyph(name: string, tone: any): any
	return ui.icon { name = name, size = 14, tone = tone or "accent" }
end

-- Simple's bar: the middle holds the title, or what takes its place.
local function bar(middle: any, extra: any): any
	return ui.row {
		height = 40, shrink = false, align = "center", gap = "none", style = { padding = { 0, 10, 0, 14 } },
		ui.row {
			width = 300, shrink = false, align = "center", style = { gap = 8 },
			dot "#ff5f57", dot "#febc2e", dot "#28c840", ui.row { width = 8 },
			icon_button { icon = "house", size = "small", tooltip = "Home", msg = "x" },
		},
		ui.spacer(), middle, ui.spacer(),
		ui.row {
			width = 300, shrink = false, align = "center", justify = "end", style = { gap = 8 },
			extra,
			icon_button { icon = "star", size = "small", tooltip = "Favorite", msg = "x" },
			icon_button { icon = "share", size = "small", tooltip = "Share", msg = "x" },
			icon_button { icon = "history", size = "small", tooltip = "Earlier chats", msg = "x" },
			icon_button { icon = "square-pen", size = "small", tooltip = "New chat", msg = "x" },
			icon_button { icon = "panel-right", size = "small", tooltip = "Panel", msg = "x" },
		},
	}
end

local function title(): any
	return small("What fills the disk", "muted")
end

local function figure(name: string, value: string): any
	return ui.column { shrink = false, style = { gap = 4 }, small(name, "muted"), ui.text { value, size = "large" } }
end

local function rows(): any
	return ui.column {
		grow = true, style = { gap = 14, padding = { 16, 18 } },
		ui.row { style = { gap = 28 }, figure("Worktrees", "906 GiB"), figure("VM disks", "648 GiB"), figure("Free", "15 GiB") },
		small("gh-runner disk", "muted"), small("mf-runner-3 disk", "muted"), small("mf-runner-2 disk", "muted"),
	}
end

local function window(height: number, top: any, inside: any, bottom: any): any
	return ui.column {
		width = W - 40, height = height, shrink = false, gap = "none",
		style = { background = "secondary", border = "all", border_color = "border", radius = 14, clip = true },
		top,
		ui.row {
			grow = true, gap = "none", align = "stretch",
			style = { background = "background", border = "all", border_color = "border", radius = 10, clip = true },
			inside,
		},
		bottom,
	}
end

local function desk(...: any): any
	return ui.column { width = W, align = "center", style = { gap = 16, padding = 20, background = "muted-foreground/30" }, ... }
end

local function note(icon: string, text: string): any
	return ui.row { align = "center", style = { gap = 8 }, glyph(icon), ui.text { text, size = "small" } }
end

-- What a click opens: what is in it, and when to restart.
local function card(): any
	return ui.column {
		width = 330, shrink = false,
		style = { gap = 12, padding = 16, background = "card", border = "all", border_color = "border", radius = 12, shadow = "0 10px 30px #00000033" },
		ui.column { style = { gap = 2 }, ui.text { "Simple 1.11.164", weight = "semibold" }, small("You have 1.11.0 · 62 MB", "muted") },
		ui.column { style = { gap = 8 }, note("sparkles", "Agents' windows open faster"), note("mic", "Dictate in any chat"), note("bug", "14 fixes") },
		small("All release notes", "accent"),
		ui.row {
			align = "center", style = { gap = 8 },
			ui.button { "Update now", variant = "primary", small = true, msg = "x" },
			ui.button { "When chats finish", variant = "outline", small = true, msg = "x" },
		},
		small("2 chats are working. Updating now stops them.", "muted"),
	}
end

local function under(content: any): any
	return ui.row { grow = true, gap = "none", align = "start", rows(), ui.column { shrink = false, style = { padding = { 8, 12 } }, content } }
end

local function progress(): any
	return ui.row {
		width = 64, height = 4, shrink = false, gap = "none", style = { background = "accent/20", radius = 999, clip = true },
		ui.row { width = 27, height = 4, shrink = false, style = { background = "accent", radius = 999 } },
	}
end

local function step(name: string, about: string, pill: any): any
	return ui.row {
		width = W - 40, shrink = false, gap = "none", align = "center",
		ui.column { width = 210, shrink = false, style = { gap = 2 }, ui.text { name, weight = "medium" }, small(about, "muted") },
		ui.column {
			grow = true, gap = "none",
			style = { background = "secondary", border = "all", border_color = "border", radius = 10, clip = true },
			ui.row { height = 40, align = "center", justify = "center", pill },
		},
	}
end

local function status(): any
	return ui.row {
		height = 30, shrink = false, align = "center", style = { gap = 18, padding = { 0, 14 } },
		small("90% used 12h 46m", "muted"), small("7% used 6d 19h", "muted"), ui.spacer(),
		ui.row { shrink = false, align = "center", style = { gap = 6 }, glyph "rocket", small("Update to 1.11.164", "accent") },
		small("681 MB", "muted"), small("Report issue", "muted"),
	}
end

-- Takes on B, cropped to the window's right corner.
local C = 560

local function corner(height: number, button: any, content: any): any
	return ui.column {
		width = C, gap = "none", style = { padding = 16, background = "muted-foreground/30" },
		ui.column {
			width = C - 32, height = height, shrink = false, gap = "none",
			style = { background = "secondary", border = "all", border_color = "border", radius = 14, clip = true },
			ui.row {
				height = 40, shrink = false, align = "center", style = { gap = 8, padding = { 0, 10, 0, 14 } },
				title(), ui.spacer(), button,
				icon_button { icon = "star", size = "small", tooltip = "Favorite", msg = "x" },
				icon_button { icon = "history", size = "small", tooltip = "Earlier chats", msg = "x" },
				icon_button { icon = "square-pen", size = "small", tooltip = "New chat", msg = "x" },
				icon_button { icon = "panel-right", size = "small", tooltip = "Panel", msg = "x" },
			},
			ui.row {
				grow = true, gap = "none", align = "start", justify = "end",
				style = { background = "background", border = "all", border_color = "border", radius = 10, clip = true, padding = { 8, 12 } },
				content,
			},
		},
	}
end

local function sheet(width: number, ...: any): any
	return ui.column {
		width = width, shrink = false,
		style = { gap = 12, padding = 14, background = "card", border = "all", border_color = "border", radius = 12, shadow = "0 10px 30px #00000033" },
		...,
	}
end

local function tinted(...: any): any
	return ui.row { height = 24, shrink = false, align = "center", style = { gap = 6, padding = { 0, 10 }, radius = 999, background = "accent/15" }, ... }
end

local function choice(icon: string, name: string, about: string, on: boolean?): any
	return ui.row {
		shrink = false, align = "center", style = { gap = 10, padding = { 7, 8 }, radius = 8, background = if on then "secondary" else nil },
		glyph(icon, if on then "accent" else "muted"),
		ui.column { grow = true, style = { gap = 1 }, ui.text { name, size = "small", weight = "medium" }, small(about, "muted") },
	}
end

local function dotted(): any
	return ui.row {
		shrink = false, align = "center", style = { gap = 3 },
		glyph "circle-arrow-up", ui.row { width = 6, height = 6, shrink = false, style = { background = "accent", radius = 999 } },
	}
end

local function split(): any
	return ui.row {
		height = 24, shrink = false, align = "center", gap = "none", style = { radius = 999, background = "accent", clip = true },
		ui.row { height = 24, align = "center", style = { padding = { 0, 8, 0, 11 } }, ui.text { "Update", size = "small", weight = "medium", style = { color = "accent-foreground" } } },
		ui.row { width = 1, height = 14, shrink = false, style = { background = "accent-foreground/40" } },
		ui.row { height = 24, align = "center", style = { padding = { 0, 8, 0, 6 } }, ui.icon { name = "chevron-down", size = 12, style = { color = "accent-foreground" } } },
	}
end

local function wide_progress(width: number): any
	return ui.row {
		width = width, height = 5, shrink = false, gap = "none", style = { background = "accent/20", radius = 999, clip = true },
		ui.row { width = math.floor(width * 0.42), height = 5, shrink = false, style = { background = "accent", radius = 999 } },
	}
end

local function story(icon: string, name: string, about: string): any
	return ui.row {
		align = "start", style = { gap = 10 },
		ui.row { width = 30, height = 30, shrink = false, align = "center", justify = "center", style = { background = "accent/15", radius = 8 }, glyph(icon) },
		ui.column { grow = true, style = { gap = 2 }, ui.text { name, size = "small", weight = "medium" }, small(about, "muted") },
	}
end

return {
	ask = "ideas and improvements for the update pill",
	width = W,
	variants = {
		{
			name = "In the bar", note = "Takes the title's place, centered in the bar. Hides the title until answered.",
			body = desk(window(230, bar(round(glyph "rocket", small("Simple 1.11.164"), small("What's new", "muted"), action "Update", close())), rows())),
		},
		{
			name = "Corner button", note = "Joins the bar's buttons; a click opens what is new and when to restart. Easier to miss.",
			body = desk(window(330, bar(title(), ui.row {
				height = 24, shrink = false, align = "center", style = { gap = 6, padding = { 0, 10 }, radius = 999, background = "accent/15" },
				ui.icon { name = "arrow-down", size = 13, tone = "accent" }, small("Update", "accent"),
			}), under(card()))),
		},
		{
			name = "One pill, start to end", note = "The same pill follows the update through, in place of the toast. Stays up longer.",
			body = desk(
				step("Offered", "Found by the daily check", round(glyph "rocket", small("Simple 1.11.164"), small("What's new", "muted"), action "Update", close())),
				step("Downloading", "Keep working", round(glyph "arrow-down", small("Downloading"), progress(), small("42%", "muted"), close())),
				step("Chats still working", "It waits for them", round(glyph "clock", small("Restarts when 2 chats finish"), action "Restart now", close())),
				step("Ready", "Nothing is running", round(glyph("check", "success"), small("Simple 1.11.164 is ready"), action "Restart", close())),
				step("After the restart", "Goes away by itself", round(glyph("check", "success"), small("Updated to 1.11.164"), small("What's new", "accent"), close()))
			),
		},
		{
			name = "Status line", note = "A quiet line at the bottom; nothing over the title bar. The easiest to miss.",
			body = desk(window(270, bar(title()), rows(), status())),
		},
		{
			name = "Icon and dot", width = C, note = "No word in the bar, one line and one button in the card. The quietest B.",
			body = corner(190, dotted(), sheet(270,
				ui.column { style = { gap = 2 }, ui.text { "Simple 1.11.164 is out", weight = "semibold" }, small("What's new", "accent") },
				ui.row { align = "center", style = { gap = 8 }, ui.button { "Update", variant = "primary", small = true, msg = "x" }, ui.button { "Later", variant = "ghost", small = true, msg = "x" } }
			)),
		},
		{
			name = "Split button", width = C, note = "One press updates; the arrow says when. The loudest in the bar.",
			body = corner(340, split(), sheet(290, ui.column {
				style = { gap = 2 },
				choice("rotate-cw", "Now", "Stops 2 working chats"),
				choice("clock", "When chats finish", "Downloads now, then waits", true),
				choice("moon", "Tonight", "At 3:00, if nothing is running"),
				choice("x", "Skip this version", "Until a newer one is out"),
			})),
		},
		{
			name = "Progress in the button", width = C, note = "B with C's steps: the button counts, the card says what comes next.",
			body = corner(250, tinted(ui.icon { name = "arrow-down", size = 13, tone = "accent" }, small("42%", "accent")), sheet(300,
				ui.row { align = "center", ui.text { "Downloading 1.11.164", weight = "semibold" }, ui.spacer(), small("42%", "muted") },
				wide_progress(270),
				small("Restarts when 2 chats finish", "muted"),
				ui.row { align = "center", style = { gap = 8 }, ui.button { "Restart when ready", variant = "outline", small = true, msg = "x" }, ui.button { "Cancel", variant = "ghost", small = true, msg = "x" } }
			)),
		},
		{
			name = "Notes first", width = C, note = "The release notes are read here, not in the browser. The largest card.",
			body = corner(390, tinted(ui.icon { name = "sparkles", size = 13, tone = "accent" }, small("What's new", "accent")), sheet(360,
				ui.row { align = "center", ui.text { "New in 1.11.164", weight = "semibold" }, ui.spacer(), small("You have 1.11.0", "muted") },
				story("zap", "Faster windows", "Agents' windows open at once."),
				story("mic", "Dictate in any chat", "Hold the key and speak."),
				story("palette", "More themes", "Pick one in View > Themes."),
				small("And 14 fixes", "muted"),
				ui.row { align = "center", style = { gap = 8 }, ui.button { "Update and restart", variant = "primary", small = true, msg = "x" }, ui.button { "When chats finish", variant = "outline", small = true, msg = "x" } }
			)),
		},
	},
}
