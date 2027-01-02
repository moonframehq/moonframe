-- What Simple shows on a computer with no coding agent: every agent it can
-- chat with, each installed by a click or by the command its maker gives, then
-- the sign-in to it. With `chat` it is only that chat's own sign-in, which its
-- agent asked for.
--
-- The `chat` provider does the work and says how it stands (`app.chat.setup`
-- and a chat's `sign_in`; crates/moonframe-chat/src/setup.rs). It installs
-- only what it lists as `installable` here; the others are a command to run.

local chat_picks: any = use "chat-picks" {}
local loading = use "loading"
local sign_in = use "sign-in"

type Props = { id: string?, service: any, chat: string?, room: any }

type State = {
	-- Every row gives its command, for a user who would rather run it.
	mine: boolean,
	-- The user looked again.
	again: boolean,
	error: string?,
}

type Agent = { id: string, name: string, maker: string, needs: string, command: string }

-- In the order shown: the three most people know, then the rest. The commands
-- are from each maker's own page, for macOS and Linux.
local AGENTS: { Agent } = {
	{ id = "claude", name = "Claude", maker = "Anthropic", needs = "Paid Claude plan or API key", command = "curl -fsSL https://claude.ai/install.sh | bash" },
	{ id = "codex", name = "Codex", maker = "OpenAI", needs = "ChatGPT plan or API key", command = "curl -fsSL https://chatgpt.com/codex/install.sh | sh" },
	{ id = "antigravity", name = "Antigravity", maker = "Google", needs = "Works with a free Google account", command = "curl -fsSL https://antigravity.google/cli/install.sh | bash" },
	{ id = "goose", name = "Goose", maker = "Open source", needs = "Set up a model with goose configure", command = "curl -fsSL https://github.com/aaif-goose/goose/releases/download/stable/download_cli.sh | bash" },
	{ id = "opencode", name = "OpenCode", maker = "Open source", needs = "API key of a model provider", command = "curl -fsSL https://opencode.ai/install | bash" },
	{ id = "copilot", name = "Copilot", maker = "GitHub", needs = "GitHub Copilot plan", command = "curl -fsSL https://gh.io/copilot-install | bash" },
	{ id = "kimi", name = "Kimi Code", maker = "Moonshot AI", needs = "Kimi account", command = "curl -fsSL https://code.kimi.com/kimi-code/install.sh | bash" },
	{ id = "omp", name = "OMP", maker = "Oh My Pi", needs = "Provider login or API key", command = "curl -fsSL https://omp.sh/install | sh" },
	{ id = "pi", name = "Pi", maker = "Open source", needs = "API key of a model provider", command = "npm install -g --ignore-scripts @earendil-works/pi-coding-agent" },
	{ id = "gemini", name = "Gemini", maker = "Google", needs = "Code Assist licence or API key", command = "npm install -g @google/gemini-cli" },
	{ id = "muse", name = "Muse Code", maker = "Meta", needs = "Muse account", command = "curl -fsSL https://dev.meta.ai/install.sh | bash" },
}

-- What a chat's sign-in, or this computer's, says now.
local function signing_in(props: Props): any
	local service = props.service or {}
	if props.chat == nil then
		return service.setup and service.setup.sign_in
	end
	for _, chat in service.chats or {} do
		if chat.id == props.chat then
			return chat.sign_in
		end
	end
	return nil
end

local function small(text: string): Element
	return ui.text { text, size = "small", tone = "muted", wrap = true }
end

local function mark(agent: string): Element
	return ui.row {
		class = "agent-setup-mark",
		width = 36,
		height = 36,
		shrink = false,
		align = "center",
		justify = "center",
		ui.icon { name = chat_picks.agent_icon(agent) },
	}
end

local function heading(title: string, about: string): Element
	return ui.column {
		shrink = false,
		style = { gap = 4 },
		ui.text { title, size = "title", weight = "semibold", wrap = true },
		small(about),
	}
end

local function row(agent: Agent, first: boolean, installs: boolean, mine: boolean, windows: any): Element
	local command = agent.command
	local tooltip = `Install {agent.name} in your user folder`
	if windows then
		command = windows[agent.id]
		tooltip = `Install {agent.name} with npm globally`
		if agent.id == "goose" then
			command = [[Invoke-WebRequest -ErrorAction Stop -Uri "https://github.com/aaif-goose/goose/releases/download/stable/download_cli.ps1" -OutFile "download_cli.ps1"; .\download_cli.ps1]]
		end
	end
	return ui.row {
		key = agent.id,
		class = "agent-setup-row",
		shrink = false,
		align = "center",
		style = { border = if first then nil else "top", border_color = "border" },
		mark(agent.id),
		ui.column {
			grow = true,
			style = { gap = 2 },
			ui.text { agent.name, weight = "semibold" },
			small(`{agent.maker} · {agent.needs}`),
			mine and ui.text { command, class = "agent-setup-command", wrap = true },
		},
		if installs and not mine
			then ui.button { "Install", small = true, variant = "outline", tooltip = tooltip, msg = { install = agent.id } }
			else ui.button { "Copy command", icon = "copy", small = true, variant = "ghost", tooltip = command, copy = command },
	}
end

-- One agent on its way: what happens to it, then what there is to press.
local function step(agent: string, title: string, about: string, ...: any): Element
	return ui.row {
		class = "agent-setup-card",
		shrink = false,
		align = "center",
		mark(agent),
		ui.column { grow = true, style = { gap = 2 }, ui.text { title, weight = "semibold" }, small(about) },
		...,
	}
end

local function list(service: any, state: State): Element
	local setup = service.setup or {}
	local installable = setup.installable or {}
	local rows: { Element } = {}
	local windows = setup.windows_commands
	for _, agent in AGENTS do
		if windows and not windows[agent.id] and agent.id ~= "goose" then continue end
		table.insert(rows, row(agent, #rows == 0, table.find(installable, agent.id) ~= nil, state.mine, windows))
	end
	if service.models then
		table.insert(rows, 1, ui.row {
			class = "agent-setup-row", shrink = false, align = "center",
			ui.icon { "bot", size = "title" },
			ui.column {
				grow = true, style = { gap = 2 },
				ui.text { "Lumen", weight = "semibold" },
				small("Built in · Connect a provider or a local endpoint."),
			},
			ui.button { "Set up models", small = true, variant = "primary", to = "app:window", msg = { open = "settings-models" } },
		})
	end
	local title, about = "Choose an agent to start", "Simple needs a coding agent on this computer to answer you."
	if service.models then
		title, about = "Connect a model to use Lumen", "Pick a model in Settings, then return here to send your message. You can also install another agent."
	elseif windows then
		if setup.looked == "failed" then
			title, about = "Couldn’t look for agents", "Check that sheprd-acp.exe runs and the x64 Visual C++ runtime is installed, then look again."
		elseif #installable == 0 then
			about = "Copy a command into PowerShell, then look again. For npm commands, install Node.js first and reopen Simple."
		else
			about = "Install an agent with npm or copy its command into PowerShell. After a manual install, look again."
		end
	elseif state.mine then
		about = "Run a command in a terminal, then come back and look again."
	elseif setup.looked == "failed" then
		title, about = "Couldn’t look for agents", "Look again, or install one here."
	end
	if #(service.hosts or {}) > 0 then
		about ..= " Or pick another computer under the message box."
	end
	local looked = if service.models then "Already connected?" else "Already have one?"
	if setup.looking then
		looked = "Looking…"
	elseif state.again and not service.models then
		looked = if setup.looked == "failed" then "That didn’t work." else "No agent found yet."
	end
	return ui.column {
		class = "agent-setup",
		grow = true,
		heading(title, about),
		ui.column { class = "agent-setup-list", grow = true, scroll = true, table.unpack(rows) },
		ui.row {
			shrink = false,
			align = "center",
			gap = "small",
			#installable > 0 and ui.button { if state.mine then "Install it for me" else "Install it myself", small = true, variant = "ghost", msg = "mine" },
			ui.spacer(),
			small(looked),
			ui.button { "Look again", small = true, variant = "ghost", disabled = setup.looking == true, msg = "look" },
		},
	}
end

return component {
	title = "Agent Setup",
	category = "Simple",
	icon = "bot",
	description = "Installs a coding agent on a computer that has none, and signs in to it; or signs in to the agent of one chat.",
	when = "Simple's chats only (components/simple-chat).",
	props = {
		["service"] = "`app.chat`",
		["chat"] = "the chat whose agent asks for a sign-in; without it, this computer's agents",
		["room"] = "sent to the shell as this first shows, for a window only as high as the field",
	},
	styles = {
		[".agent-setup"] = { padding = { 4, 20, 14, 20 }, gap = 14 },
		[".agent-setup-list"] = { gap = 0, background = "card", border = "all", border_color = "border", radius = 12, clip = true },
		[".agent-setup-row"] = { padding = { 7, 14 }, gap = 12 },
		[".agent-setup-card"] = { padding = 16, gap = 12, background = "card", border = "all", border_color = "border", radius = 12 },
		[".agent-setup-command"] = { font = "mono", size = "small", color = "muted-foreground" },
		[".agent-setup-mark"] = { background = "secondary", radius = 9 },
	},
	example = { service = { setup = { looked = "ready", installable = { "claude" } } } },

	init = function(previous: State?, props: Props): (State, { any }?)
		local state: State = previous or { mine = false, again = false }
		state.again, state.error = false, nil
		return state, if props.room ~= nil then { { to = "shell", msg = props.room } } else nil
	end,

	update = function(state: State, msg: any, props: Props): (State?, { any }?)
		local function tell(what: any): (State, { any })
			state.error = nil
			what.chat = props.chat
			what.id = "agent-setup"
			return state, { { to = "provider:chat", msg = what } }
		end
		if msg == "mine" then
			state.mine = not state.mine
			return state, nil
		elseif msg == "look" then
			state.again = true
			return state, { { to = "provider:chat", msg = { refresh = true } } }
		elseif msg == "stop" then
			return tell { cancel_install = true }
		elseif msg == "by-hand" then
			state.mine = true
			return tell { cancel_install = true }
		elseif msg == "not-now" then
			return tell { cancel_sign_in = true }
		elseif type(msg) ~= "table" then
			return nil, nil
		elseif msg.install then
			state.again = false
			return tell { install = msg.install }
		elseif msg.reply then
			state.error = if msg.ok then nil else msg.error
			return state, nil
		end
		-- The rest is from `sign-in`. What is typed there goes on, never kept.
		local asked = signing_in(props)
		if asked == nil then
			return nil, nil
		elseif msg.cancel then
			return tell { cancel_sign_in = true }
		elseif msg.code then
			return tell { sign_in_code = msg.code }
		elseif msg.token then
			for _, method in asked.methods or {} do
				if method.kind == "token" then
					return tell { sign_in = asked.agent, method = method.id, key = msg.token }
				end
			end
		elseif msg.sign_in then
			return tell { sign_in = asked.agent, method = msg.method }
		end
		return nil, nil
	end,

	build = function(props: Props, state: State)
		local service = props.service or {}
		if service.unavailable then
			return ui.column {
				class = "agent-setup", grow = true, justify = "end",
				ui.text { "Lumen is unavailable. Re-enable it or choose another agent below.", wrap = true },
			}
		end
		if props.chat and service.needs_model then
			return ui.row {
				align = "center", gap = "small",
				ui.column { grow = true, small(if service.alternatives then "Choose another model to continue this chat." else "Connect a model to continue this chat.") },
				ui.button { "Models", small = true, variant = "outline", to = "app:window", msg = { open = "settings-models" } },
			}
		end
		local setup = service.setup or {}
		local problem = state.error and ui.text { state.error, size = "small", tone = "danger", wrap = true }
		local asked = signing_in(props)
		if asked then
			local auth = asked.auth or {}
			local form = ui.column {
				class = "agent-setup-card",
				shrink = false,
				ui.row { align = "center", style = { gap = 12 }, mark(asked.agent), ui.text { `Sign in to {asked.name}`, weight = "semibold" } },
				sign_in {
					id = `sign-in-{asked.agent}`,
					name = asked.name,
					auth = auth,
					methods = asked.methods,
					dismiss = if props.chat then nil else "not-now",
				},
				-- Its command may never give a page to open.
				auth.status == "verifying" and ui.row { ui.button { "Cancel", small = true, variant = "ghost", msg = "not-now" } },
				problem,
			}
			if props.chat then
				return form
			end
			return ui.column { class = "agent-setup", grow = true, justify = "end", form }
		elseif props.chat then
			return ui.column {}
		end
		local install = setup.install
		if install == nil then
			if not problem then
				return list(service, state)
			end
			return ui.column { grow = true, gap = "none", list(service, state), ui.row { style = { padding = { 0, 20, 10, 20 } }, problem } }
		end
		local card = if install.error
			then step(
				install.agent,
				`{install.name} was not installed`,
				install.error,
				ui.button { "Install it myself", small = true, variant = "ghost", msg = "by-hand" },
				ui.button { "Try again", small = true, variant = "primary", msg = { install = install.agent } }
			)
			else step(install.agent, `Installing {install.name}`, install.step or "", loading { text = "" }, ui.button { "Cancel", small = true, variant = "outline", msg = "stop" })
		return ui.column { class = "agent-setup", grow = true, justify = "end", card, problem }
	end,
}
