-- The scheduler on the user's other computers, in the Schedules page: which
-- there are, reading what would be installed on one, and how that goes. The
-- `chat` provider does it (crates/moonframe-chat/src/scheduler/elsewhere.rs)
-- and reaches none of them before its button is pressed.

local icon_button = use "icon-button"
local loading = use "loading"
local progress = use "progress"

type Host = {
	id: string,
	name: string,
	state: string,
	error: string?,
	ssh_config: boolean?,
	system: string?,
	mac: boolean?,
	chats: boolean?,
	step: string?,
	sent: number?,
	size: number?,
	stays: boolean?,
	update: boolean?,
}

type Props = {
	hosts: { Host }?,
	host: Host?,
	dismissed: boolean?,
	shown: { all: boolean?, remove: string? }?,
}

-- Shown before the rest is asked for.
local FEW = 3
local STEPS = { "check", "download", "copy", "verify", "start" }
local STEP_NAMES: { [string]: string } = {
	check = "Look at the computer",
	download = "Download the scheduler",
	copy = "Copy it there",
	verify = "Verify the copy",
	start = "Start it, and keep it running",
}

local function note(text: string, tone: any?): Element
	return ui.text { text, size = "small", tone = tone or "muted", wrap = true }
end

local function ask(op: string, host: Host): any
	return { scheduler = "elsewhere", op = op, host = host.id }
end

local function megabytes(bytes: number): string
	return string.format("%.1f", bytes / 1e6)
end

local function heading(title: string, said: string): Element
	return ui.row {
		align = "center", shrink = false, gap = "normal",
		ui.icon { name = "server", size = "large", tone = "accent" },
		ui.column { grow = true, gap = "none", ui.text { title, size = "large", weight = "semibold", truncate = true }, note(said) },
	}
end

local function point(icon: any, title: string, said: string): Element
	return ui.row {
		align = "start", shrink = false, gap = "normal",
		ui.icon { name = icon, tone = "muted" },
		ui.column { grow = true, gap = "none", ui.text { title, weight = "medium", wrap = true }, note(said) },
	}
end

local function warning(said: string): Element
	return ui.row {
		align = "start", shrink = false, gap = "small",
		ui.icon { name = "triangle-alert", size = "small", tone = "warning" },
		ui.column { grow = true, note(said) },
	}
end

local function review(host: Host): Element
	return ui.column {
		shrink = false, gap = "large",
		heading(`Install on {host.name}?`, `{host.system} · connected over SSH`),
		ui.column {
			class = "schedule-hosts-card", shrink = false,
			point("download", "Adds the Moonframe scheduler", "For your user only. It needs no administrator password."),
			if host.mac
				then point("power", "Starts when you log in there", "It keeps running until that Mac is off, or you log out.")
				else point("power", "Starts with the computer", "It keeps running after you log out, where the computer allows that."),
			point("lock", "Opens no network port", "Simple reaches it through your existing SSH login."),
			point("circle-check", "You still approve every schedule", "Approvals happen here, in Simple."),
		},
		not host.chats and warning(`Sheprd's chat program is not on {host.name}. Install Sheprd there as well to run chats on it.`),
		warning(`Agents that can run commands on {host.name} as you could also change its schedules. Install only on a computer you trust.`),
		ui.row {
			align = "center", shrink = false,
			ui.spacer(),
			ui.button { "Cancel", variant = "ghost", msg = ask("stop", host) },
			ui.button { "Install", variant = "primary", msg = ask("install", host) },
		},
	}
end

local function installing(host: Host): Element
	local at = table.find(STEPS, host.step or "") or 1
	local steps: { Element } = {}
	for index, name in STEPS do
		local copying = name == "copy" and index == at and (host.size or 0) > 0
		table.insert(steps, ui.row {
			key = name, align = "center", shrink = false, gap = "normal",
			if index < at then ui.icon { name = "circle-check", tone = "success" }
				elseif index == at then ui.icon { name = "loader-circle", tone = "accent", spin = true }
				else ui.icon { name = "circle", tone = "muted" },
			ui.row { grow = true, ui.text { STEP_NAMES[name], tone = if index > at then "muted" else nil } },
			copying and note(`{megabytes(host.sent or 0)} of {megabytes(host.size or 0)} MB`),
			name == "check" and host.system and note(host.system),
		})
		if copying then
			table.insert(steps, progress { value = (host.sent or 0) / (host.size or 1), percent = false })
		end
	end
	return ui.column {
		shrink = false, gap = "large",
		heading(`Installing on {host.name}`, "It goes on in the background while Simple is open."),
		ui.column { class = "schedule-hosts-card", shrink = false, table.unpack(steps) },
		-- Too late once the copy is whole: it takes a moment from there.
		at <= 3 and ui.row { shrink = false, ui.spacer(), ui.button { "Stop", variant = "outline", msg = ask("stop", host) } },
	}
end

local function row(host: Host, first: boolean, removing: boolean): Element
	local on = host.state == "on"
	local said, tone = if host.ssh_config then "From SSH config" else "From Sheprd", nil :: string?
	if host.error then
		said, tone = host.error, "warning"
	elseif on and host.stays then
		said, tone = "Scheduler installed", "success"
	elseif on then
		said, tone = "Installed, but it stops when you log out there. Run “loginctl enable-linger” on it, then install again.", "warning"
	elseif host.state == "unfinished" then
		said, tone = "The install did not finish.", "warning"
	end
	local actions: Element
	if host.state == "looking" then
		actions = loading { text = "Connecting…" }
	elseif host.state == "stopping" then
		actions = loading { text = "Stopping…" }
	elseif host.state == "removing" then
		actions = loading { text = "Removing…" }
	elseif removing then
		actions = ui.row {
			align = "center", shrink = false,
			ui.button { "Keep", small = true, variant = "ghost", msg = { hosts = {} } },
			ui.button { "Remove", small = true, variant = "danger", msg = ask("remove", host) },
		}
		said, tone = "Remove the scheduler and all schedules on this computer?", nil
	elseif on or host.state == "unfinished" then
		local again = if host.update then "Update" elseif not on or not host.stays then "Install again" else nil
		actions = ui.row {
			align = "center", shrink = false,
			again and ui.button { again, small = true, variant = "outline", msg = ask("install", host) },
			icon_button { icon = "trash-2", size = "small", tooltip = "Remove the scheduler", msg = { hosts = { remove = host.id } } },
		}
	else
		actions = ui.button {
			if host.error then "Try again" else "Install remotely",
			small = true, variant = if first then "primary" else "outline", msg = ask("look", host),
		}
	end
	return ui.row {
		key = host.id, align = "center", shrink = false, gap = "normal",
		ui.icon { name = "server", tone = "muted" },
		ui.column { grow = true, gap = "none", ui.text { host.name, weight = "medium", truncate = true }, note(said, tone) },
		actions,
	}
end

local EXAMPLE: { Host } = {
	{ id = "a", name = "studio", state = "new" },
	{ id = "b", name = "framework", state = "on", stays = true },
	{ id = "c", name = "homelab", state = "new", ssh_config = true },
}

return component {
	title = "Schedule Hosts",
	category = "Simple",
	icon = "server",
	description = "The user's other computers, each with a button that installs the scheduler there, and that install as it goes.",
	when = "Inside the Schedules page, which alone may ask the `chat` provider for it.",
	props = {
		["hosts"] = "the computers, as the provider's `elsewhere` tells them",
		["host"] = "instead of the list: the one being looked at or installed on",
		["dismissed"] = "a plain list, without the suggestion over it",
		["shown"] = "`all` of a long list; `remove`, the id of the one whose removal is asked about",
	},
	example = { hosts = EXAMPLE },
	styles = {
		[".schedule-hosts-card"] = { background = "list-hover", padding = 14, radius = 10, gap = 12 },
	},
	build = function(props: Props): any
		if props.host then
			return if props.host.state == "review" then review(props.host) else installing(props.host)
		end
		local hosts = props.hosts or {}
		if #hosts == 0 then
			return ui.row { height = 0, shrink = false }
		end
		local shown: { all: boolean?, remove: string? } = props.shown or {}
		local suggests = not props.dismissed
		-- What is installed, or was tried, comes first and is never left out.
		local rows: { Element } = {}
		local plain: { Host } = {}
		for _, host in hosts do
			-- One being connected to stays where its button was pressed.
			if (host.state == "new" or host.state == "looking") and not host.error then
				table.insert(plain, host)
				continue
			end
			if host.state ~= "new" then suggests = false end
			table.insert(rows, row(host, false, shown.remove == host.id))
		end
		for index, host in plain do
			if index > FEW and not shown.all then
				table.insert(rows, ui.row {
					shrink = false,
					ui.button { `Show {#plain - FEW} more`, small = true, variant = "ghost", msg = { hosts = { all = true } } },
				})
				break
			end
			table.insert(rows, row(host, suggests and index == 1, false))
		end
		if not suggests then
			return ui.column {
				shrink = false, gap = "normal",
				ui.divider(),
				ui.text { "Other computers", size = "small", weight = "semibold" },
				table.unpack(rows),
			}
		end
		return ui.column {
			class = "schedule-hosts-card", shrink = false,
			ui.text { "Keep schedules running on your other computers", weight = "semibold", wrap = true },
			note("Chats there can wake on time while this computer is closed. Simple connects to a computer only when you press its button."),
			ui.divider(),
			ui.column { shrink = false, gap = "normal", table.unpack(rows) },
			ui.row { shrink = false, ui.spacer(), ui.button { "Not now", small = true, variant = "ghost", msg = { scheduler = "elsewhere", op = "dismiss" } } },
		}
	end,
}
