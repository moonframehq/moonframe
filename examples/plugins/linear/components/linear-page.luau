-- The Linear app's window: the user's issues, or how to get to them.

local empty_state = use "empty-state"
local issues_page = use "issues-page"

type Props = {
	state: any,
	-- The issues, which are not in the state.
	work: any,
	-- Days since 1970-01-01.
	today: number?,
	width: number,
	-- How the user's Linear account stands: "in", "out", "ask", "denied" or "none".
	account: string,
	-- What lets it ask for the chat panel.
	chat_key: string?,
}

local LINEAR = { name = "Linear", color = "#5e6ad2" }

local function outside(props: any): any
	local account, problem = props.account, props.work.problem
	local shown: any = if account == "none" then { title = "Not in this build", message = "This build of Simple has no accounts." }
		elseif account == "denied" then { title = "Linear is off for this app", message = "You said no to it. Allow it in Settings, under Connections.", action = "Open Settings", to = "app:window", msg = { open = "settings-connections" } }
		elseif account == "in" and problem then { title = "Linear did not answer", message = problem, action = "Try again", msg = "refresh" }
		elseif account == "in" then { title = "Reading Linear…" }
		elseif account == "ask" then { title = "Your Linear issues, here", message = "You are signed in. Allow this app to show and change your issues.", action = "Allow", msg = "connect" }
		else { title = "Your Linear issues, here", message = "Sign in with a personal key. It stays in your Keychain.", action = "Connect Linear", msg = "connect" }
	return ui.column {
		grow = true, align = "center", justify = "center",
		empty_state { icon = "square-kanban", title = shown.title, message = shown.message, action = shown.action, msg = shown.msg, to = shown.to },
	}
end

return component {
	title = "Linear Page",
	category = "Linear",
	icon = "square-kanban",
	description = "The Linear app's window: the issues, or how to connect Linear.",
	when = "Inside the Linear plugin only.",
	props = {
		["state"] = "the mod's state",
		["work"] = "the issues, which are not in the state",
		["today"] = "days since 1970-01-01",
		["width"] = "the window's width",
		["account"] = "how the Linear account stands: in, out, ask, denied or none",
		["chat_key"] = "lets it ask for the chat panel",
	},
	example = { account = "out", width = 900, state = {}, work = {} },

	build = function(props: Props): any
		if not props.work.team or props.account ~= "in" then
			return outside(props)
		end
		return issues_page {
			state = props.state, work = props.work, today = props.today, width = props.width, service = LINEAR, chat_key = props.chat_key,
		}
	end,
}
