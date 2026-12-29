-- Mockups for a Browser tab in Simple: one page you and the agent both use.
-- Draw with Simple's look: copy apps/simple/{style.luau,components} and
-- design/simple-agent-clicks/icons into an empty folder DIR, then
--   moonframe --user DIR mockup render design/simple-browser/mockups.luau
-- The page is a made-up site: a real `ui.browser` draws blank headless.
local icon_button = use "icon-button"
local tabs = use "tabs"

local W, H = 1200, 720
local HUE = "#d97757" -- the agent's color
local INK, SOFT, LINE = "#1d1b18", "#7a746b", "#e4dfd6" -- the site's own

local function small(text: string, weight: any?): any
	return ui.text { text, size = "small", weight = weight }
end
local function muted(text: string): any
	return ui.text { text, size = "small", tone = "muted" }
end
local function ink(text: string, size: any?, weight: any?, color: string?): any
	return ui.text { text, size = size or "small", weight = weight, style = { color = color or INK } }
end
local function at(x: number, y: number, body: any): any
	return ui.row { float = { left = x, top = y }, body }
end
local function dot(color: string, size: number): any
	return ui.row { width = size, height = size, shrink = false, style = { background = color, radius = 999 } }
end
local function tool(icon: string, tooltip: string, active: boolean?): any
	return icon_button { icon = icon, size = "small", tooltip = tooltip, active = active, msg = "x" }
end
local function button(label: string, icon: string, primary: boolean?): any
	return ui.button { label, icon = icon :: any, small = true, variant = if primary then "primary" else nil, msg = "x" }
end

-- The window's title bar.
local function bar(): any
	return ui.row {
		height = 41, shrink = false, align = "center", gap = "small",
		style = { padding = { 0, 10, 0, 14 }, border = "bottom", border_color = "border" },
		dot("#ff5f57", 12), dot("#febc2e", 12), dot("#28c840", 12),
		ui.spacer(), muted "Test the sign-up form", ui.spacer(),
		tool("history", "Chats"), tool("square-pen", "New chat"),
	}
end

-- The site under test.
local function field(x: number, y: number, w: number, label: string, value: string, edge: string?): { any }
	return {
		at(x, y, ink(label, "small", "medium")),
		at(x, y + 22, ui.row {
			width = w, height = 38, align = "center",
			style = { padding = { 0, 12 }, radius = 8, background = "#ffffff", border = "all", border_color = edge or LINE },
			ink(value),
		}),
	}
end

local function site(w: number, h: number, over: { any }): any
	local form = math.min(380, w - 80)
	local x = math.floor((w - form) / 2)
	local out: { any } = {
		at(0, 0, ui.row {
			width = w, height = 54, align = "center", style = { padding = { 0, 28 }, gap = 22, background = "#fffdf9", border = "bottom", border_color = LINE },
			ink("Crumb", "title", "bold", "#b4532a"), ui.spacer(), ink("Menu", nil, nil, SOFT), ink("Shops", nil, nil, SOFT), ink("Sign in", nil, "medium"),
		}),
		at(x, 88, ink("Create your account", "title", "bold")),
		at(x, 118, ink("Order ahead and skip the line.", nil, nil, SOFT)),
	}
	for _, list in {
		field(x, 154, form, "Name", "Ada Park"),
		field(x, 228, form, "Email", "test@crumb.example"),
		field(x, 302, form, "Password", "••••••••••", "#c0392b"),
	} do
		for _, item in list do
			table.insert(out, item)
		end
	end
	table.insert(out, at(x, 368, ink("Use at least 12 characters", nil, nil, "#c0392b")))
	table.insert(out, at(x, 402, ui.row {
		width = form, height = 42, align = "center", justify = "center", style = { radius = 8, background = "#b4532a" },
		ink("Sign up", nil, "semibold", "#ffffff"),
	}))
	for _, item in over do
		table.insert(out, item)
	end
	return ui.row { width = w, height = h, shrink = false, style = { background = "#faf6ef" }, table.unpack(out) }
end

local function pointer(x: number, y: number): { any }
	return {
		at(x - 4, y - 4, ui.icon { name = "app-agent-pointer-edge" :: any, size = 28, style = { color = "#ffffff" } }),
		at(x - 4, y - 4, ui.icon { name = "app-agent-pointer" :: any, size = 28, style = { color = HUE } }),
		at(x + 20, y + 20, ui.row { style = { background = HUE, radius = 999, padding = { 3, 9 }, shadow = "0 2px 8px #00000033" }, ink("Claude", nil, "medium", "#ffffff") }),
	}
end

-- The chat.
local function said(text: string): any
	return ui.row { justify = "end", ui.row { style = { background = "secondary", radius = 12, padding = { 8, 12 } }, small(text) } }
end
local function step(icon: string, text: string, busy: boolean?): any
	return ui.row {
		align = "center", style = { gap = 8 },
		if busy then ui.icon { name = "loader-circle", size = "small", tone = "accent" } else ui.icon { name = icon :: any, size = "small", tone = "muted" },
		if busy then small(text) else muted(text),
	}
end
local function box(...: any): any
	return ui.column { shrink = false, style = { padding = { 12, 14 }, gap = 10, radius = 12, border = "all", border_color = "border", background = "card" }, ... }
end
local function ask(): any
	return box(ui.row { align = "center", muted "Reply to Claude", ui.spacer(), tool("arrow-up", "Send") })
end
local function chat(width: number, foot: any, ...: any): any
	return ui.column {
		width = width, shrink = false, style = { padding = 16, gap = 14 },
		ui.column { style = { gap = 14 }, ... }, ui.spacer(), foot,
	}
end
local function working(): (any, any, any, any, any, any)
	return said "Try signing up on localhost:3000",
		small "I'll fill in the form with a test account.",
		step("globe", "Opened localhost:3000"), step("text-cursor-input", "Filled in 3 fields"),
		step("camera", "Took a screenshot"), step("mouse-pointer-click", "Clicking Sign up", true)
end

local function strip(): any
	return ui.row {
		height = 40, shrink = false, align = "center", style = { padding = { 0, 8 }, border = "bottom", border_color = "border" },
		tabs { variant = "compact", selected = "browser", add = "x", tabs = { { id = "browser", label = "Browser", icon = "globe" }, { id = "notes", label = "Notes" } } },
	}
end
local function address(): any
	return ui.row {
		grow = true, height = 28, align = "center", style = { gap = 6, padding = { 0, 10 }, radius = 7, background = "secondary" },
		ui.icon { name = "globe", size = "small", tone = "muted" }, small "localhost:3000/signup",
	}
end
local function toolbar(annotating: boolean?): any
	return ui.row {
		height = 42, shrink = false, align = "center", style = { gap = 4, padding = { 0, 8 }, border = "bottom", border_color = "border" },
		tool("arrow-left", "Back"), tool("arrow-right", "Forward"), tool("rotate-cw", "Reload"), address(),
		tool("smartphone", "Screen size"), tool("message-square-plus", "Annotate", annotating), button("Pause agent", "pause"),
	}
end
local function panel(width: number, ...: any): any
	return ui.column { width = width, shrink = false, gap = "none", style = { border = "left", border_color = "border" }, ... }
end
local function window(...: any): any
	return ui.column {
		width = W, height = H, gap = "none", style = { background = "background" },
		bar(), ui.row { grow = true, gap = "none", align = "stretch", ... },
	}
end

local function pin(x: number, y: number, n: string): any
	return at(x, y, ui.row { width = 24, height = 24, align = "center", justify = "center", style = { radius = 999, background = "#2f7ff0", border = "all", border_color = "#ffffff" }, ink(n, nil, "semibold", "#ffffff") })
end
local function ring(x: number, y: number, w: number, h: number): any
	return at(x, y, ui.row { width = w, height = h, style = { radius = 10, border = "all", border_color = "#2f7ff0", background = "#2f7ff01a" } })
end

-- One picture of the page after each thing the agent did.
local function shot(icon: string, text: string, now: boolean?): any
	return ui.column {
		width = 148, shrink = false, style = { gap = 6 },
		ui.column {
			height = 62, style = { radius = 7, padding = { 9, 40 }, gap = 5, background = "#faf6ef", border = "all", border_color = if now then "accent" else "border" },
			ui.row { height = 5, width = 40, style = { background = INK, radius = 2 } },
			ui.row { height = 7, style = { background = "#ffffff", border = "all", border_color = LINE, radius = 2 } },
			ui.row { height = 7, style = { background = "#ffffff", border = "all", border_color = LINE, radius = 2 } },
			ui.row { height = 8, style = { background = "#b4532a", radius = 2 } },
		},
		ui.row { align = "center", style = { gap = 5 }, ui.icon { name = icon :: any, size = "small", tone = if now then "accent" else "muted" }, if now then small(text) else muted(text) },
	}
end

-- Sheprd's marks: a dashed amber box and a number, and blue under the pointer.
local AMBER = "#f59e0b"
local function mark(x: number, y: number, w: number, h: number, n: string): { any }
	return {
		at(x, y, ui.row { width = w, height = h, style = { radius = 3, border = "all", border_color = AMBER, background = `{AMBER}14` } }),
		at(x - 10, y - 10, ui.row { width = 20, height = 20, align = "center", justify = "center", style = { radius = 999, background = AMBER }, ink(n, nil, "bold", "#111111") }),
	}
end
local function noted(): { any }
	local out: { any } = {}
	for _, list in { mark(234, 296, 392, 96, "1"), mark(234, 396, 392, 54, "2") } do
		for _, item in list do
			table.insert(out, item)
		end
	end
	table.insert(out, at(240, 250, ui.row { width = 380, height = 38, style = { radius = 3, border = "all", border_color = "#0d99ff", background = "#0d99ff14" } }))
	table.insert(out, at(240, 231, ui.row { style = { background = "#0d99ff", radius = 3, padding = { 1, 6 } }, ink("input 380×38", nil, nil, "#ffffff") }))
	return out
end
local function note(n: string, what: string, words: string, picture: any): any
	return ui.row {
		align = "start", style = { gap = 8 },
		ui.row { width = 20, height = 20, shrink = false, align = "center", justify = "center", style = { radius = 999, background = AMBER }, ink(n, nil, "bold", "#111111") },
		ui.column { grow = true, style = { gap = 5 }, muted(what), small(words), picture },
		ui.icon { name = "x", size = "small", tone = "muted" },
	}
end
-- What waits to be sent, in the message box: the notes, then a message.
local function notes(): any
	return box(
		ui.row { align = "center", style = { gap = 6 }, small("2 notes", "medium"), ui.spacer(), ui.button { "Region", small = true, msg = "x" }, ui.button { "Whole page", small = true, msg = "x" } },
		note("1", "Password", "Say this before I type", ui.column {
			style = { radius = 6, padding = 8, gap = 4, background = "#faf6ef" },
			ui.row { height = 22, align = "center", style = { padding = { 0, 8 }, radius = 5, background = "#ffffff", border = "all", border_color = "#c0392b" }, ink "••••••••••" },
			ink("Use at least 12 characters", nil, nil, "#c0392b"),
		}),
		note("2", "Button, Sign up", "Grey until it is long enough", ui.row { height = 26, align = "center", justify = "center", style = { radius = 6, background = "#b4532a" }, ink("Sign up", nil, "semibold", "#ffffff") }),
		ui.row { align = "center", muted "Add a message, or just send", ui.spacer(), tool("arrow-up", "Send", true) }
	)
end

local PANEL = 740
local STAGE = 860

return {
	ask = "a Browser tab in Simple",
	width = W,
	height = H,
	variants = {
		{
			name = "Toolbar", note = "A familiar browser bar in the panel; every control always shows.",
			body = window(chat(W - PANEL, ask(), working()), panel(PANEL, strip(), toolbar(), site(PANEL, 597, pointer(440, 420)))),
		},
		{
			name = "Floating bar", note = "The page fills the tab; one bar floats over its foot, and covers some of it.",
			body = window(chat(W - PANEL, ask(), working()), panel(PANEL, strip(), site(PANEL, 639, {
				pointer(440, 420)[1], pointer(440, 420)[2], pointer(440, 420)[3],
				at(80, 572, ui.row {
					width = 580, height = 48, align = "center",
					style = { gap = 6, padding = { 0, 10 }, radius = 999, background = "background", border = "all", border_color = "border", shadow = "0 8px 24px #00000033" },
					tool("arrow-left", "Back"), tool("rotate-cw", "Reload"), address(), tool("smartphone", "Screen size"), tool("message-square-plus", "Annotate"), button("Pause agent", "pause"),
				}),
			}))),
		},
		{
			name = "Stage and steps", note = "The page leads, the chat steps aside; each step keeps a picture. Needs a wide window.",
			body = window(
				ui.column {
					width = STAGE, shrink = false, gap = "none", style = { border = "right", border_color = "border" },
					toolbar(), site(STAGE, 517, pointer(500, 420)),
					ui.row {
						grow = true, align = "center", style = { gap = 14, padding = { 0, 16 }, border = "top", border_color = "border" },
						shot("globe", "Opened page"), shot("text-cursor-input", "Typed name"), shot("text-cursor-input", "Typed email"), shot("text-cursor-input", "Typed password"), shot("mouse-pointer-click", "Clicking", true),
					},
				},
				chat(W - STAGE, ask(), said "Try signing up on localhost:3000", small "I'll fill in the form with a test account.", step("loader-circle", "Using the browser, step 5", true))
			),
		},
		{
			name = "Annotating", note = "Click what you mean and say it; the comments wait in the message box.",
			body = window(
				chat(W - PANEL, box(
					ui.row {
						align = "center", style = { gap = 8, padding = { 7, 10 }, radius = 8, background = "secondary" },
						ui.icon { name = "message-square-plus", size = "small", tone = "accent" }, small("2 comments on localhost:3000", "medium"), ui.spacer(), ui.icon { name = "x", size = "small", tone = "muted" },
					},
					ui.row { align = "center", muted "Add a message, or just send", ui.spacer(), tool("arrow-up", "Send", true) }
				), said "Try signing up on localhost:3000", small "The password was refused: the form wants 12", small "characters, but only says so afterwards."),
				panel(PANEL, strip(), toolbar(true), site(PANEL, 597, {
					ring(174, 296, 392, 94), pin(554, 284, "1"), ring(174, 396, 392, 54), pin(554, 384, "2"),
					at(250, 462, ui.column {
						width = 320, style = { gap = 10, padding = 12, radius = 12, background = "background", border = "all", border_color = "border", shadow = "0 8px 24px #00000040" },
						muted "Button, Sign up",
						small "Keep this grey until the password is long enough",
						ui.row { align = "center", style = { gap = 6 }, ui.button { "Remove", small = true, msg = "x" }, ui.spacer(), ui.button { "Save", small = true, variant = "primary", msg = "x" } },
					}),
				}))
			),
		},
		{
			name = "C with notes", note = "C, annotated as in Sheprd: notes are written beside the page, never over it.",
			body = window(
				ui.column {
					width = STAGE, shrink = false, gap = "none", style = { border = "right", border_color = "border" },
					toolbar(true), site(STAGE, 517, noted()),
					ui.row {
						grow = true, align = "center", style = { gap = 14, padding = { 0, 16 }, border = "top", border_color = "border" },
						shot("globe", "Opened page"), shot("text-cursor-input", "Typed name"), shot("text-cursor-input", "Typed email"), shot("text-cursor-input", "Typed password"), shot("mouse-pointer-click", "Clicked", true),
					},
				},
				chat(W - STAGE, notes(), said "Try signing up on localhost:3000", small "The form wants 12 characters, but", small "only says so afterwards.")
			),
		},
	},
}
