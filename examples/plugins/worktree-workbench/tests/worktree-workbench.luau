local MAIN_REPO = "/Users/dev/code/moonframe"
local WT_FEATURE = "/Users/dev/.herdr/worktrees/moonframe/feat-bench"
local WT_DETACHED = "/Users/dev/.moonframe/worktrees/moonframe/detached-check"

local PROJECTS = {
	projects = {
		{
			path = MAIN_REPO,
			name = "moonframe",
			home = "~/code",
			branch = "main",
			added = 5,
			deleted = 2,
			files = 1,
			worktrees = {
				{ path = MAIN_REPO, branch = "main", primary = true },
				{ path = WT_FEATURE, branch = "feat-bench", primary = false },
				{ path = WT_DETACHED, branch = "HEAD", primary = false },
			},
		},
		{
			path = WT_FEATURE,
			name = "feat-bench",
			home = "~/.herdr/worktrees/moonframe",
			branch = "feat-bench",
			added = 42,
			deleted = 7,
			files = 3,
			worktrees = {
				{ path = MAIN_REPO, branch = "main", primary = true },
				{ path = WT_FEATURE, branch = "feat-bench", primary = false },
				{ path = WT_DETACHED, branch = "HEAD", primary = false },
			},
		},
		{
			path = WT_DETACHED,
			name = "detached-check",
			home = "~/.moonframe/worktrees/moonframe",
			branch = "HEAD",
			added = 0,
			deleted = 0,
			files = 0,
			worktrees = {
				{ path = MAIN_REPO, branch = "main", primary = true },
				{ path = WT_FEATURE, branch = "feat-bench", primary = false },
				{ path = WT_DETACHED, branch = "HEAD", primary = false },
			},
		},
	},
}

local CHATS = {
	available = true,
	chats = {
		{ id = "wt1", owner = "shell", cwd = WT_FEATURE, status = "live", view = { title = "Build workbench" } },
		{ id = "wt-sub", owner = "shell", cwd = `{WT_FEATURE}/apps/simple`, status = "live", view = { title = "Subdir chat" } },
		{ id = "wt-detached", owner = "shell", cwd = WT_DETACHED, status = "live", view = { title = "Detached worktree" } },
		{ id = "wt-primary", owner = "shell", cwd = MAIN_REPO, status = "live", view = { title = "Main checkout" } },
		{ id = "numbered", owner = "shell", cwd = WT_FEATURE, status = "live", view = { title = "Windowed chat" } },
		{ id = "scratch", owner = "shell", cwd = "/tmp/not-a-repo", status = "live", view = { title = "Scratch chat" } },
		{ id = "internal", owner = "ideas", cwd = WT_FEATURE, status = "live", view = { title = "Internal chat" } },
		{ id = "remote", owner = "shell", host = { id = "studio", name = "Studio" }, cwd = "/home/remote/.local/state/moonframe/chats/r1", status = "live", view = { title = "Remote chat" } },
	},
}

local function show(app: PluginTestApp, window: string?, current: string?)
	app.topic("simple/chats", {
		current = current,
		window = window,
		titles = {},
		heard = 0,
	})
end

local function staged_windows(app: PluginTestApp): { string }
	return app.state("worktree-workbench-button").windows
end

return {
	["handles nil providers and ignores non-worktree chats"] = function(test: PluginTest)
		local app = test.open "simple"
		-- Before any providers or chats arrive.
		test.equal(app.text("worktree-workbench"), "")
		test.equal(staged_windows(app), {})

		-- Active chat with nil app.chat / app.projects stays silent.
		show(app, "chat-wt1", "wt1")
		test.equal(app.text("worktree-workbench"), "")
		test.equal(staged_windows(app), {})

		-- Populate providers; worktree chat lights up immediately.
		app.host("chat", CHATS)
		app.host("projects", PROJECTS)
		test.equal(staged_windows(app), { "chat-wt1" })
		local shown = app.text("worktree-workbench")
		test.has(shown, "moonframe")
		test.has(shown, "feat-bench")
		test.has(shown, "+42")
		test.has(shown, "−7")
		test.has(shown, "3 files")
		test.has(shown, "Changes")
		test.has(shown, "Files")
		test.has(shown, "Terminal")

		-- Numbered window chat never lights up, even if cwd is a worktree.
		show(app, "window-1", "numbered")
		test.equal(staged_windows(app), {})
		test.equal(app.text("worktree-workbench"), "")

		-- Chat outside app.projects never lights up.
		show(app, "chat-scratch", "scratch")
		test.equal(staged_windows(app), {})
		test.equal(app.text("worktree-workbench"), "")

		-- Chat owned by an internal service (not shell) never lights up.
		show(app, "chat-internal", "internal")
		test.equal(staged_windows(app), {})
		test.equal(app.text("worktree-workbench"), "")

		-- Remote chat running outside local project worktrees never lights up.
		show(app, "chat-remote", "remote")
		test.equal(staged_windows(app), {})
		test.equal(app.text("worktree-workbench"), "")

		-- No active chat (e.g. Home) clears the stage.
		show(app, nil, nil)
		test.equal(staged_windows(app), {})
		test.equal(app.text("worktree-workbench"), "")
	end,

	["resolves subdirectories, primary checkouts and detached HEAD"] = function(test: PluginTest)
		local app = test.open "simple"
		app.host("chat", CHATS)
		app.host("projects", PROJECTS)

		-- Subdirectory inside a worktree resolves to its worktree root.
		show(app, "chat-wt-sub", "wt-sub")
		test.equal(staged_windows(app), { "chat-wt-sub" })
		local sub = app.text("worktree-workbench")
		test.has(sub, "moonframe")
		test.has(sub, "feat-bench")
		test.has(sub, "+42")

		-- Detached HEAD falls back to folder name and hides zero diff counts.
		show(app, "chat-wt-detached", "wt-detached")
		test.equal(staged_windows(app), { "chat-wt-detached" })
		local detached = app.text("worktree-workbench")
		test.has(detached, "moonframe")
		test.has(detached, "detached-check")
		test.lacks(detached, "+0")

		-- Primary checkout worktree chat also lights up.
		show(app, "chat-wt-primary", "wt-primary")
		test.equal(staged_windows(app), { "chat-wt-primary" })
		local primary = app.text("worktree-workbench")
		test.has(primary, "moonframe")
		test.has(primary, "main")
		test.has(primary, "1 file")
		test.has(primary, "+5")
		test.has(primary, "−2")
	end,

	["switches tabs cleanly and remembers tab selection per chat"] = function(test: PluginTest)
		local app = test.open "simple"
		app.host("chat", CHATS)
		app.host("projects", PROJECTS)
		show(app, "chat-wt1", "wt1")

		test.equal(app.state("worktree-workbench").tab, "changes")

		app.send("worktree-workbench", { tab = "files" })
		test.equal(app.state("worktree-workbench").tabs["chat-wt1"], "files")

		app.send("worktree-workbench", { tab = "terminal" })
		test.equal(app.state("worktree-workbench").tabs["chat-wt1"], "terminal")

		-- Unknown tab names are ignored.
		app.send("worktree-workbench", { tab = "invalid" })
		test.equal(app.state("worktree-workbench").tabs["chat-wt1"], "terminal")

		-- Another worktree chat keeps its own tab choice.
		show(app, "chat-wt-primary", "wt-primary")
		app.send("worktree-workbench", { tab = "changes" })
		test.equal(app.state("worktree-workbench").tabs["chat-wt-primary"], "changes")
		test.equal(app.state("worktree-workbench").tabs["chat-wt1"], "terminal")
	end,

	["dismisses per chat and reopens from the status-bar button"] = function(test: PluginTest)
		local app = test.open "simple"
		app.host("chat", CHATS)
		app.host("projects", PROJECTS)
		show(app, "chat-wt1", "wt1")
		test.equal(staged_windows(app), { "chat-wt1" })

		-- Dismiss for chat-wt1 clears the stage and hides the workbench.
		app.send("worktree-workbench", { dismiss = "chat-wt1" })
		test.equal(staged_windows(app), {})
		test.equal(app.text("worktree-workbench"), "")
		test.equal(app.state("worktree-workbench").dismissed["chat-wt1"], true)

		-- Switching to another worktree chat still opens its workbench.
		show(app, "chat-wt-primary", "wt-primary")
		test.equal(staged_windows(app), { "chat-wt-primary" })
		test.has(app.text("worktree-workbench"), "main")

		-- Returning to chat-wt1 respects its dismissed state.
		show(app, "chat-wt1", "wt1")
		test.equal(staged_windows(app), {})
		test.equal(app.text("worktree-workbench"), "")

		-- Clicking the status-bar button reopens chat-wt1's workbench.
		app.send("worktree-workbench-button", { toggle = "chat-wt1" })
		test.equal(staged_windows(app), { "chat-wt1" })
		test.has(app.text("worktree-workbench"), "feat-bench")

		-- Clicking it again collapses chat-wt1's workbench.
		app.send("worktree-workbench-button", { toggle = "chat-wt1" })
		test.equal(staged_windows(app), {})
		test.equal(app.text("worktree-workbench"), "")
	end,

	["clears stage when a worktree disappears from app.projects"] = function(test: PluginTest)
		local app = test.open "simple"
		app.host("chat", CHATS)
		app.host("projects", PROJECTS)
		show(app, "chat-wt1", "wt1")
		test.equal(staged_windows(app), { "chat-wt1" })

		-- Worktree removed from projects provider clears stage automatically.
		app.host("projects", { projects = {} })
		test.equal(staged_windows(app), {})
		test.equal(app.text("worktree-workbench"), "")
	end,

	["shows a clear fallback when Project Editor is unavailable"] = function(test: PluginTest)
		-- Starter app does not ship project-editor or git-workspace.
		local app = test.open "moonframe"
		app.host("chat", CHATS)
		app.host("projects", PROJECTS)
		show(app, "chat-wt1", "wt1")

		test.has(app.text("worktree-workbench"), "Git Workspace unavailable")

		app.send("worktree-workbench", { tab = "files" })
		test.has(app.text("worktree-workbench"), "Project Editor is turned off")
		test.has(app.text("worktree-workbench"), "Settings → Plugins")

		-- Terminal tab falls back cleanly to ui.terminal without error.
		app.send("worktree-workbench", { tab = "terminal" })
		test.has(app.text("worktree-workbench"), "feat-bench")
	end,

	["other mods cannot drive the workbench or its status button"] = function(test: PluginTest)
		local app = test.open "simple"
		app.host("chat", CHATS)
		app.host("projects", PROJECTS)
		show(app, "chat-wt1", "wt1")

		local ok1, err1 = pcall(app.send, "worktree-workbench", { dismiss = "chat-wt1" }, "settings-plugins")
		test.equal(ok1, false)
		test.has(tostring(err1), "guarded")

		-- The first rejection stays on the sender. Check the button in a clean workspace.
		local fresh = test.open "simple"
		local ok2, err2 = pcall(fresh.send, "worktree-workbench-button", { toggle = "chat-wt1" }, "settings-plugins")
		test.equal(ok2, false)
		test.has(tostring(err2), "guarded")
	end,
}
