-- What a guest sees between opening an invitation and being in the note:
-- who invited them, how to show who they are, and what the host answered.
-- The provider says where they stand; the panel drawing this sends it on.
local avatar = use "avatar"
local dialog = use "dialog"
local loading = use "loading"
local sign_in = use "sign-in"

-- Fixed here: a host never picks the page its guests are sent to.
local PAGE = "https://github.com/login/device"

type Door = { at: string, host: string, account: string?, code: string?, login: string?, why: string? }
type Props = { door: Door, name: string? }

local FAILED: { [string]: string } = {
	declined = "The sign-in was declined on GitHub.",
	expired = "The code ran out before it was entered.",
}

local function way(icon: any, title: string, detail: string, msg: any, first: boolean?): any
	return ui.row {
		class = if first then "note-door-way note-door-first" else "note-door-way",
		gap = "normal", align = "center", shrink = false, msg = msg,
		ui.icon { name = icon },
		ui.column { grow = true, gap = "none", ui.text { title, weight = "medium" }, ui.text { detail, size = "small", tone = "muted", truncate = true } },
		ui.icon { name = "chevron-right", size = "small", tone = "muted" },
	}
end

local function wide(text: string, msg: any, variant: any, icon: any?): any
	return ui.button { text, icon = icon, variant = variant, msg = msg }
end

-- The title, the line under it, and what there is to do.
local function stage(props: Props): (string, string, { any })
	local door = props.door
	local host = door.host
	if door.at == "code" then
		return "Check it’s you", "Simple never sees your password.", {
			sign_in {
				id = "github", name = "GitHub", icon = "github", methods = { { kind = "device" } },
				auth = { status = "pending", host = "github.com", code = door.code, url = PAGE },
			},
			ui.text { "Only enter a code you see here in Simple, never one someone sends you.", size = "small", tone = "muted", wrap = true },
		}
	elseif door.at == "failed" then
		return "Not signed in", FAILED[door.why or ""] or "GitHub could not be reached.", {
			wide("Try Again", { door = "sign_in" }, "primary", "github"),
		}
	elseif door.at == "wrong" then
		return "Wrong account", `This invite is for @{door.account}.`, {
			ui.row { class = "note-door-who", align = "center", gap = "small", shrink = false, ui.icon { name = "circle-user" }, ui.text { `Signed in as @{door.login}`, truncate = true } },
			wide("Use Another Account", { door = "sign_in" }, "primary", "github"),
			wide(`Ask {host} to Let Me In`, { door = "knock" }, "outline"),
		}
	elseif door.at == "asking" then
		return `Waiting for {host}`, `They see that you are @{door.login}.`, { loading { text = "Waiting for an answer…" } }
	elseif door.at == "refused" then
		return "Not this time", `{host} didn’t let you in.`, { wide("Close", "door-close", "outline") }
	elseif door.at == "welcome" and not door.account then
		local name = string.match(props.name or "", "^%s*(.-)%s*$") or ""
		return `{host} invited you to a note`, "Choose how to show who you are.", {
			way("github", "GitHub", "Enter a short code on github.com", { door = "sign_in" }, true),
			way("circle-user", "Just a name", `Join as {name}, not checked`, { door = "name" }),
		}
	end
	return `{host} invited you to a note`, if door.account then `The invite is for @{door.account} on GitHub.` else "Signing in with GitHub.", {
		loading { text = "Asking GitHub for a code…" },
	}
end

return component {
	title = "Note Door", category = "Simple", icon = "log-in", guarded = true,
	description = "How a guest of a shared note shows who they are.",
	when = "Simple's shared note only, which sends its answers to the chat provider.",
	props = {
		["door"] = "where the guest stands, as the provider tells it, with the host's name",
		["name"] = "the name they typed, for an invitation that takes one",
	},
	example = { door = { at = "welcome", host = "Anna" }, name = "Ben" },
	styles = {
		[".note-door"] = { padding = { 8, 14 }, gap = 14 },
		[".note-door-way"] = { border = true, border_color = "border", radius = 10, padding = { 11, 13 } },
		[".note-door-way:hover"] = { background = "list-hover" },
		[".note-door-first"] = { border_color = "accent", background = "accent/8" },
		[".note-door-who"] = { background = "secondary", radius = 10, padding = 12 },
	},
	build = function(props: Props)
		local title, detail, rest = stage(props)
		return dialog {
			open = true, dismiss = "door-close", width = 420, plain = true,
			ui.column {
				class = "note-door",
				ui.row { justify = "center", shrink = false, avatar { name = props.door.host, letters = 2, shape = "circle", size = "xlarge" } },
				ui.column {
					gap = "small", align = "center", shrink = false,
					ui.text { title, size = "large", weight = "semibold" },
					ui.text { detail, size = "small", tone = "muted", wrap = true },
				},
				table.unpack(rest),
			},
		}
	end,
}
