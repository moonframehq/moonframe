local function panel(branch: any, agent: string, modes: any, brief: string): any
	local fork = branch.before ~= nil
	local fallback = fork and branch.error == "The window snapshot for this message is unavailable."
	local start = {
		start = agent, modes = modes, context = brief, cwd = "user:mods/window-*",
		branch_from = branch.chat, before = branch.before, text_only = fallback or nil,
	}
	return ui.column { gap = "small", padding = "small", style = { radius = 10, background = "secondary" },
		ui.text { if fork then "Fork from this message" else "Duplicate chat", weight = "semibold" },
		ui.text { if fallback then "Start with an empty window and the earlier conversation. Reattach any files before sending." elseif fork then "Open the earlier conversation and window with this message ready to edit. Reattach any files before sending." else "Copy the conversation and current window, including saved inputs.", size = "small", wrap = true },
		ui.text { "The original stays unchanged. A fresh agent session gets recent text on your first send. Tool history and attachments stay behind.", size = "small", wrap = true, tone = "muted" },
		branch.error and ui.text { branch.error, wrap = true, size = "small" },
		ui.row { gap = "small", justify = "end",
			ui.button { "Cancel", small = true, variant = "ghost", disabled = branch.waiting ~= nil, to = "shell", msg = { branch = false } },
			ui.button { if branch.waiting then "Opening…" elseif fallback then "Fork text only" elseif fork then "Open fork" else "Duplicate",
				small = true, variant = "primary", disabled = branch.waiting ~= nil, to = "shell", msg = { branch_start = start } },
		},
	}
end

return component {
	title = "Copy Conversation",
	category = "Data",
	icon = "git-branch",
	description = "Confirm the scope of a local conversation copy.",
	when = "Inside agent-chat, before opening a new local session.",
	props = { ["branch"] = "Chosen prompt or chat", ["agent"] = "Agent", ["modes"] = "Initial modes", ["brief"] = "Window instructions" },
	example = { branch = { chat = "demo", before = "e2" }, agent = "claude", modes = {}, brief = "" },
	build = function(props: any)
		return panel(props.branch, props.agent, props.modes, props.brief)
	end,
}
