-- Mockups for signing in to someone's shared note or chat in Simple, and for
-- the owner's side of it. See plans/simple-sharing.md, step 3, Names.
-- Draw with Simple's look: copy apps/simple/style.luau into an empty folder
-- DIR, then `moonframe --user DIR mockup render FILE --light`.
local avatar = use "avatar"
local sign_in = use "sign-in"

local FABIEN = { name = "Fabien Penso", color = "#5b8def" }
local MAYA = { name = "Maya Chen", color = "#d9649a" }
local LEO = { name = "Leo Martin", color = "#22a99a" }
local SAM = { name = "Sam Ortiz", color = "#e3814f" }

local function face(who: any, size: string?): any
	return avatar { name = who.name, color = who.color, letters = if size == "small" then 1 else 2, shape = "circle", size = size or "large" }
end
local function small(text: string, tone: any?): any
	return ui.text { text, size = "small", tone = tone or "muted", wrap = true }
end
local function line(): any
	return ui.row { height = 1, shrink = false, style = { background = "border" } }
end
local function panel(width: number, ...: any): any
	return ui.column { width = width, gap = "normal", shrink = false,
		style = { background = "card", border = "all", border_color = "border", radius = 12, padding = 16, shadow = "0 8px 30px #0000001f" }, ... }
end
local function head(icon: any, title: string, right: any?): any
	return ui.row { align = "center", gap = "small", shrink = false, ui.icon { name = icon, size = "small" }, ui.text { title, weight = "semibold" }, ui.spacer(), right }
end
local function button(text: string, variant: any?, icon: any?): any
	return ui.button { text, icon = icon, small = true, variant = variant or "outline", msg = "x" }
end
local function step(label: string, body: any): any
	return ui.column { gap = "small", shrink = false, ui.text { label, size = "small", weight = "medium", tone = "muted" }, body }
end
local function verified(login: string): any
	return ui.row { gap = "small", align = "center", hug = true, ui.icon { name = "badge-check", size = "small", tone = "success" }, small(`@{login} on GitHub`) }
end
local function person(who: any, detail: any, right: any?): any
	return ui.row { align = "center", gap = "small", shrink = false, face(who),
		ui.column { grow = true, gap = "none", ui.text { who.name, weight = "medium", truncate = true }, if type(detail) == "string" then small(detail) else detail }, right }
end
local function code_state(id: string): any
	return sign_in { id = `mockup-{id}`, name = "GitHub", icon = "github",
		auth = { status = "pending", host = "github.com", code = "WDJB-MJHT", url = "https://github.com/login/device" }, methods = { { kind = "device" } } }
end
local NOTE = "Trip ideas\n\n- Two nights in Granada\n- Book the Alhambra early\n- Lunch in Córdoba"
local function note(): any
	return ui.column { shrink = false, style = { border = "all", border_color = "border", radius = 8, padding = { 10, 12 } }, ui.text { NOTE, wrap = true } }
end
local function board(...: any): any
	return ui.row { align = "start", style = { gap = 22, padding = 26, background = "secondary" }, ... }
end

-- A: everything in the Shared note panel that ships today.
local function in_panel(): any
	return board(
		step("1. Maya opens the invite", panel(330,
			head("notebook-pen", "Shared note"),
			person(FABIEN, "Invited @mayachen"),
			small "This invite only works for that GitHub account.",
			ui.button { "Continue with GitHub", icon = "github", variant = "primary", msg = "x" },
			small "Fabien sees your GitHub name and picture. Nothing else.")),
		step("2. She enters a code", panel(330,
			head("notebook-pen", "Shared note"),
			code_state "a",
			small "Only enter a code you see here in Simple, never one someone sends you.")),
		step("3. She's in", panel(330,
			head("notebook-pen", "Shared note", ui.text { "Live", size = "small", tone = "success" }),
			person(MAYA, verified "mayachen", small "You"),
			person(FABIEN, verified "fabienpenso", small "Host"),
			note())))
end

-- B: a window of its own, with a company's sign-in beside GitHub.
local function way(icon: any, title: string, detail: string, strong: boolean?): any
	return ui.row { gap = "normal", align = "center", shrink = false,
		style = { border = "all", border_color = if strong then "accent" else "border", radius = 10, padding = { 11, 13 }, background = if strong then "accent/8" else nil },
		ui.icon { name = icon }, ui.column { grow = true, gap = "none", ui.text { title, weight = "medium" }, small(detail) },
		ui.icon { name = "chevron-right", size = "small", tone = "muted" } }
end
local function welcome(title: string, detail: string, ...: any): any
	return ui.column { width = 420, height = 500, shrink = false, gap = "normal", justify = "center",
		style = { background = "card", border = "all", border_color = "border", radius = 14, padding = 30, shadow = "0 8px 30px #0000001f" },
		ui.row { justify = "center", shrink = false, face(FABIEN, "xlarge") },
		ui.column { gap = "small", align = "center", shrink = false, ui.text { title, size = "large", weight = "semibold" }, ui.text { detail, size = "small", tone = "muted" } },
		... }
end
local function own_window(): any
	return board(
		welcome("Fabien invited you to Trip ideas", "Choose how to show it's you.",
			way("github", "GitHub", "Enter a short code on github.com", true),
			way("building-2", "Acme", "Your company account"),
			way("user", "Just a name", "Fabien has to let you in"),
			ui.row { justify = "center", small "Encrypted. Fabien's files stay private." }),
		welcome("Check it's you", "Simple never sees your password.", code_state "b"),
		welcome("Wrong account", "This invite is for @mayachen.",
			ui.column { shrink = false, style = { background = "secondary", radius = 10, padding = 12 }, person(MAYA, "Signed in as @maya-work") },
			ui.button { "Use Another Account", icon = "github", variant = "primary", msg = "x" },
			ui.button { "Ask Fabien to Let Me In", variant = "outline", msg = "x" }))
end

-- C: read at once, sign in when there is something to do.
local function look_first(): any
	return board(
		step("1. She can read right away", panel(360,
			head("notebook-pen", "Shared note", small "Viewing"),
			note(),
			ui.row { gap = "small", align = "center", shrink = false, style = { background = "accent/8", radius = 10, padding = { 10, 12 } },
				ui.icon { name = "lock", size = "small", tone = "accent" }, ui.column { grow = true, small("Sign in to write", "normal") }, button("GitHub", "primary", "github") })),
		step("2. She signs in without leaving it", panel(360,
			head("notebook-pen", "Shared note", small "Viewing"),
			note(), line(), code_state "c")),
		step("3. She can write", panel(360,
			head("notebook-pen", "Shared note", ui.text { "Live", size = "small", tone = "success" }),
			note(),
			person(MAYA, verified "mayachen", small "You"))))
end

-- D: what the owner sees, whichever of the three is picked.
local function radio(title: string, detail: string, on: boolean): any
	return ui.row { gap = "small", align = "center", shrink = false, style = { padding = { 7, 9 }, radius = 8, background = if on then "secondary" else nil },
		ui.column { grow = true, gap = "none", ui.text { title, weight = "medium" }, small(detail) }, on and ui.icon { name = "check", size = "small" } }
end
local function field(label: string, value: string): any
	return ui.column { gap = "small", shrink = false, ui.text { label, size = "small", weight = "medium" },
		ui.row { shrink = false, style = { border = "all", border_color = "border", radius = 8, padding = { 7, 10 } }, ui.text { value, size = "small", truncate = true } } }
end
local function owner(): any
	return board(
		step("Invite", panel(330,
			head("user-plus", "Invite to Trip ideas"),
			ui.column { gap = "none", shrink = false,
				radio("One GitHub account", "A forwarded link won't work", true),
				radio("Anyone at Acme", "Signs in with the company account", false),
				radio("Anyone with the link", "First to open it gets in", false) },
			ui.row { gap = "small", align = "center", shrink = false, style = { border = "all", border_color = "border", radius = 8, padding = { 7, 10 } }, face(MAYA, "normal"), ui.text { "@mayachen" }, ui.spacer(), small "Maya Chen" },
			ui.button { "Copy Invite for Maya", icon = "link", variant = "primary", msg = "x" })),
		step("People", panel(370,
			head("users", "3 here", button "End for All"),
			ui.column { gap = "small", shrink = false, style = { background = "warning/10", radius = 10, padding = 12 },
				ui.text { "Wants to join", size = "small", weight = "semibold" },
				person(SAM, verified "samortiz"),
				small "Opened the invite you made for @mayachen.",
				ui.row { gap = "small", shrink = false, ui.spacer(), button "Decline", button("Let In", "primary") } },
			person(FABIEN, verified "fabienpenso", small "You"),
			person(MAYA, verified "mayachen", button "Can edit"),
			person(LEO, "Typed this name", button "Can view"))),
		step("Settings, once per company", panel(330,
			head("building-2", "Company sign-in"),
			field("Name", "Acme"),
			field("Sign-in address", "https://acme.okta.com"),
			field("Client ID", "0oa8f2kq1x"),
			small "Works with Okta, Entra, Keycloak and others that offer code sign-in. No secret to paste.",
			ui.row { shrink = false, ui.spacer(), button "Test", button("Save", "primary") })))
end

return {
	ask = "signing in to something shared in Simple",
	width = 1100,
	variants = {
		{ name = "In the panel", note = "Sign-in happens in today's Shared note panel. Smallest change; little room for more ways in.", width = 1090, body = in_panel() },
		{ name = "Its own window", note = "A welcome window with every way in. Clearest, and fits company sign-in; one more step.", width = 1360, body = own_window() },
		{ name = "Look first", note = "Read at once, sign in to write. Quickest, but a forwarded link can be read.", width = 1180, body = look_first() },
		{ name = "Owner's side", note = "Goes with any of the three.", width = 1140, body = owner() },
	},
}
