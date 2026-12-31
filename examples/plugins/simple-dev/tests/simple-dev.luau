local WORKTREE_A = "/Users/dev/.herdr/worktrees/moonframe/worktree-alpha"
local WORKTREE_B = "/Users/dev/code/moonframe"

local PROJECTS = {
	projects = {
		{
			path = WORKTREE_B,
			branch = "main",
			worktrees = {
				{ path = WORKTREE_B, branch = "main" },
				{ path = WORKTREE_A, branch = "feat/dev-runner" },
			},
		},
		{
			path = "/Users/dev/code/other-repo",
			branch = "main",
			worktrees = {
				{ path = "/Users/dev/code/other-repo", branch = "main" },
			},
		},
	},
}

local function open_simple(test: PluginTest): PluginTestApp
	local app = test.open "simple"
	app.host("simple-dev", {
		available = true,
		tools = { just = true, cargo = true },
		checks = {},
	})
	return app
end

return {
	["shows a clone empty state when no moonframe checkout is found"] = function(test: PluginTest)
		local app = open_simple(test)
		app.host("projects", {
			projects = {
				{
					path = "/Users/dev/code/notes",
					branch = "main",
					worktrees = { { path = "/Users/dev/code/notes", branch = "main" } },
				},
			},
		})
		local drawn = app.text "simple-dev"
		test.has(drawn, "No moonframe checkout found")
		test.has(drawn, "git clone https://github.com/moonframehq/moonframe ~/code/moonframe")
		-- Never runs commands automatically.
		test.equal(app.sent "simple-dev", {})
	end,

	["detects the active chat worktree and sends allowlisted actions on click"] = function(test: PluginTest)
		local app = open_simple(test)
		app.host("projects", PROJECTS)
		app.host("chat", {
			chats = {
				{ id = "chat-1", cwd = WORKTREE_A, owner = "shell", status = "live" },
			},
		})
		app.topic("simple/chats", { current = "chat-1", titles = {}, heard = 0 })

		local drawn = app.text "simple-dev"
		test.has(drawn, "feat/dev-runner")
		test.has(drawn, "Launch Dev Simple")
		test.has(drawn, "Check Luau")
		test.has(drawn, "Check Sizes & Sorting")
		test.has(drawn, "Run Simple Tests")
		test.equal(app.sent "simple-dev", {})

		-- Explicit user clicks send exact allowlisted provider messages.
		app.send("simple-dev", { launch_dev = WORKTREE_A })
		test.equal(app.sent "simple-dev", { { action = "launch_dev", cwd = WORKTREE_A } })

		app.send("simple-dev", { run_check = "luau", cwd = WORKTREE_A })
		test.equal(app.sent "simple-dev", { { action = "run_check", check = "luau", cwd = WORKTREE_A } })

		-- Unknown check ids are ignored.
		app.send("simple-dev", { run_check = "rm -rf /", cwd = WORKTREE_A })
		test.equal(app.sent "simple-dev", {})

		-- Provider state updates render stop button, PID, duration, and output log.
		app.host("simple-dev", {
			available = true,
			tools = { just = true, cargo = true },
			dev = {
				status = "running",
				cwd = WORKTREE_A,
				pid = 4242,
				log = "started\n",
			},
			checks = {
				luau = {
					id = "luau",
					status = "passed",
					cwd = WORKTREE_A,
					command = "just types apps/simple",
					duration_ms = 1400,
					exit_code = 0,
					output = "ok: types in apps/simple\n",
				},
			},
		})
		local updated = app.text "simple-dev"
		test.has(updated, "Stop Dev Simple")
		test.has(updated, "PID 4242")
		test.has(updated, "1.4s")
		test.has(updated, "ok: types in apps/simple")
	end,

	["validates component names and displays screenshot results"] = function(test: PluginTest)
		local app = open_simple(test)
		app.host("projects", PROJECTS)
		app.sent "simple-dev"

		app.send("simple-dev", { component_input = true, value = "../evil" })
		app.send("simple-dev", { shot_component = WORKTREE_B })
		test.equal(app.sent "simple-dev", {})
		test.has(app.text "simple-dev", "valid component name")

		app.send("simple-dev", { component_input = true, value = "card" })
		app.send("simple-dev", { shot_component = WORKTREE_B })
		test.equal(app.sent "simple-dev", {
			{ action = "screenshot", cwd = WORKTREE_B, mode = "component", component = "card" },
		})

		app.host("simple-dev", {
			available = true,
			tools = { just = true, cargo = true },
			checks = {},
			shot = {
				status = "done",
				mode = "component",
				component = "card",
				cwd = WORKTREE_B,
				path = `{WORKTREE_B}/target/components/card.png`,
				preview = "/tmp/simple-dev-1.png",
				duration_ms = 850,
				output = "ok\n",
			},
		})
		local drawn = app.text "simple-dev"
		test.has(drawn, "target/components/card.png")
		test.has(drawn, "850ms")
		test.has(drawn, "Copy Path")
	end,

	["is guarded so other mods cannot trigger commands"] = function(test: PluginTest)
		local app = open_simple(test)
		app.host("projects", PROJECTS)
		app.sent "simple-dev"

		local ok, problem = pcall(app.send, "simple-dev", { launch_dev = WORKTREE_B }, "settings-plugins")
		test.equal(ok, false)
		test.has(tostring(problem), "guarded")
		test.equal(app.sent "simple-dev", {})
	end,
}
