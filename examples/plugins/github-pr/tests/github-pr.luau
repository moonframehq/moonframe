local REPO = "/Users/me/code/moonframe"
local WT = "/Users/me/.herdr/worktrees/moonframe/feat-pr"

local PROJECTS = {
	projects = {
		{
			path = REPO,
			name = "moonframe",
			home = "~/code",
			branch = "main",
			worktrees = {
				{ path = REPO, branch = "main", primary = true },
				{ path = WT, branch = "feat/github-pr-plugin", primary = false },
			},
		},
	},
}

local CHATS = {
	available = true,
	chats = {
		{ id = "plain", owner = "shell", agent = "claude", cwd = "/Users/me/.config/moonframe/mods/window-1", status = "live", view = { title = "General" } },
		{ id = "remote", owner = "shell", agent = "claude", host = "studio", cwd = "/home/me/.local/state/moonframe/chats/r1", status = "live", view = { title = "Remote" } },
		{ id = "wt-chat", owner = "shell", agent = "claude", cwd = `{WT}/examples/plugins`, status = "live", view = { title = "PR plugin" } },
	},
}

local function setup(test: PluginTest): PluginTestApp
	local app = test.open "simple"
	app.host("projects", PROJECTS)
	app.host("chat", CHATS)
	return app
end

local function prompt_sends(app: PluginTestApp): number
	local count = 0
	for _, msg in app.sent "chat" do
		if type(msg) == "table" and (msg.send ~= nil or msg.prompt ~= nil or msg.poke ~= nil) then
			count += 1
		end
	end
	return count
end

return {
	["stays quiet and falls back cleanly when no worktree is active"] = function(test: PluginTest)
		local app = setup(test)
		test.has(app.text "github-pr", "No worktree active")
		test.equal(#app.sent "github-pr", 0)

		-- Plain chat outside any project worktree.
		app.topic("simple/chats", { current = "plain", titles = {}, heard = 0 })
		test.has(app.text "github-pr", "No worktree active")
		test.equal(#app.sent "github-pr", 0)

		-- Remote chat is not a local worktree.
		app.topic("simple/chats", { current = "remote", titles = {}, heard = 0 })
		test.has(app.text "github-pr", "No worktree active")
		test.equal(#app.sent "github-pr", 0)
	end,

	["resolves worktree from active chat or new-chat folder and inspects once"] = function(test: PluginTest)
		local app = setup(test)
		app.topic("simple/chats", { current = "wt-chat", titles = {}, heard = 0 })
		test.equal(app.sent "github-pr", { { inspect = WT } })
		test.has(app.text "github-pr", "moonframe · feat/github-pr-plugin")
		test.has(app.text "github-pr", "Reading GitHub…")

		-- Repeated chat updates for the same worktree do not re-inspect.
		app.host("chat", CHATS)
		test.equal(#app.sent "github-pr", 0)

		-- Switching to a chat with no worktree clears the provider.
		app.topic("simple/chats", { current = "plain", titles = {}, heard = 0 })
		test.equal(app.sent "github-pr", { { clear = true } })
		test.has(app.text "github-pr", "No worktree active")

		-- A new chat with `folder` inspects that worktree immediately.
		app.topic("simple/chats", { current = nil, folder = REPO, titles = {}, heard = 0 })
		test.equal(app.sent "github-pr", { { inspect = REPO } })
		test.has(app.text "github-pr", "moonframe · main")
	end,

	["no-PR empty state suggests opening a PR and lists other open PRs"] = function(test: PluginTest)
		local app = setup(test)
		app.topic("simple/open", { n = 1, chat = "wt-chat", window = 0 })
		app.sent "github-pr"
		app.host("github-pr", {
			available = true,
			path = WT,
			loading = false,
			other_prs = {
				{
					number = 408,
					title = "Tighten sidebar spacing",
					url = "https://github.com/moonframehq/moonframe/pull/408",
					draft = false,
					head_ref = "fix/sidebar",
					base_ref = "main",
					merge_state = "clean",
					review_decision = "review_required",
					checks_summary = { total = 2, passed = 2, failed = 0, pending = 0, skipped = 0, cancelled = 0 },
				},
			},
		})
		local shown = app.text "github-pr"
		test.has(shown, "No pull request yet")
		test.has(shown, "Open PR in chat")
		test.has(shown, "Your other open PRs")
		test.has(shown, "Tighten sidebar spacing")

		-- Collapsing hides the rows; expanding brings them back.
		app.send("github-pr", "toggle_others")
		test.lacks(app.text "github-pr", "Tighten sidebar spacing")
		app.send("github-pr", "toggle_others")
		test.has(app.text "github-pr", "Tighten sidebar spacing")

		-- Clicking Open PR in chat uses app:suggest, never auto-sends.
		app.sent "chat"
		app.send("github-pr", { suggest_open_pr = { branch = "feat/github-pr-plugin" } })
		local suggested = app.state("shell").suggested
		test.equal(suggested.by, "github-pr")
		test.has(suggested.text, "feat/github-pr-plugin")
		test.has(suggested.text, "open a GitHub pull request")
		test.equal(prompt_sends(app), 0)
		test.has(app.text "github-pr", "Added suggestion to the chat box.")
	end,

	["renders published.json PR, checks, links, and two-step merge confirmation"] = function(test: PluginTest)
		local app = setup(test)
		local sample = test.json "providers/github-pr/published.json"
		sample.path = WT
		app.topic("simple/chats", { current = "wt-chat", titles = {}, heard = 0 })
		app.sent "github-pr"
		app.host("github-pr", sample)

		local shown = app.text "github-pr"
		test.has(shown, "#412")
		test.has(shown, "Add GitHub PR status plugin for Simple")
		test.has(shown, "feat/github-pr-plugin → main")
		test.has(shown, "Ready to merge")
		test.has(shown, "Approved")
		test.has(shown, "ci / test")
		test.has(shown, "Merge PR")
		test.lacks(shown, "Fix CI")
		test.lacks(shown, "Confirm merge")

		-- Clicking a check or PR link opens it via app:open; non-https is ignored.
		app.asked()
		app.send("github-pr", { link = "https://github.com/moonframehq/moonframe/pull/412" })
		local opened = app.asked()
		test.equal(#opened, 1)
		test.has(tostring(opened[1].shown), "https://github.com/moonframehq/moonframe/pull/412")
		app.send("github-pr", { link = "javascript:alert(1)" })
		test.equal(#app.asked(), 0)

		-- Step 1: clicking Merge PR shows inline confirmation without calling provider.
		app.send("github-pr", { ask_merge = 412 })
		test.equal(#app.sent "github-pr", 0)
		test.has(app.text "github-pr", "Merge #412 into main?")
		test.has(app.text "github-pr", "Confirm merge")

		-- Cancel dismisses confirmation cleanly.
		app.send("github-pr", "cancel_merge")
		test.lacks(app.text "github-pr", "Confirm merge")

		-- Step 2: choose rebase and confirm sends the merge command to the provider.
		app.send("github-pr", { ask_merge = 412 })
		app.send("github-pr", { merge_method = "rebase" })
		app.send("github-pr", { do_merge = { path = WT, number = 412, head_oid = sample.pr.head_oid } })
		test.equal(app.sent "github-pr", {
			{ merge = { path = WT, number = 412, method = "rebase", head_oid = sample.pr.head_oid } },
		})

		-- Manual refresh requests a forced inspect.
		app.send("github-pr", "refresh")
		test.equal(app.sent "github-pr", { { inspect = WT, force = true } })
	end,

	["failing checks and conflicts offer Fix CI and Merge main suggestions"] = function(test: PluginTest)
		local app = setup(test)
		app.topic("simple/chats", { current = "wt-chat", titles = {}, heard = 0 })
		app.sent "github-pr"
		app.host("github-pr", {
			available = true,
			path = WT,
			loading = false,
			pr = {
				number = 99,
				title = "Refactor parser",
				url = "https://github.com/moonframehq/moonframe/pull/99",
				state = "open",
				draft = false,
				base_ref = "main",
				head_ref = "feat/parser",
				mergeable = "conflicting",
				merge_state = "dirty",
				review_decision = "changes_requested",
				checks = {
					{ name = "ci / clippy", state = "failed", url = "https://github.com/moonframehq/moonframe/runs/1" },
					{ name = "ci / test", state = "passed" },
				},
				checks_summary = { total = 2, passed = 1, failed = 1, pending = 0, skipped = 0, cancelled = 0 },
				can_merge = false,
			},
			other_prs = {},
		})

		local shown = app.text "github-pr"
		test.has(shown, "Merge conflicts")
		test.has(shown, "Changes requested")
		test.has(shown, "Fix CI")
		test.has(shown, "Merge main")
		test.has(shown, "ci / clippy")

		app.sent "chat"
		app.send("github-pr", { suggest_fix_ci = { number = 99, failed = { "ci / clippy" } } })
		local fix = app.state("shell").suggested
		test.equal(fix.by, "github-pr")
		test.has(fix.text, "PR #99")
		test.has(fix.text, "ci / clippy")
		test.equal(prompt_sends(app), 0)

		app.send("github-pr", { suggest_merge_base = { number = 99, base = "main", head = "feat/parser", conflicted = true } })
		local merge_msg = app.state("shell").suggested
		test.equal(merge_msg.by, "github-pr")
		test.has(merge_msg.text, "PR #99")
		test.has(merge_msg.text, "merge conflicts with main")
		test.equal(prompt_sends(app), 0)
	end,

	["degrades cleanly when gh is missing or merge fails with GitHub fallback"] = function(test: PluginTest)
		local app = setup(test)
		app.topic("simple/chats", { current = "wt-chat", titles = {}, heard = 0 })
		app.sent "github-pr"

		app.host("github-pr", {
			available = false,
			error_kind = "missing_gh",
			reason = "GitHub CLI (gh) is not installed.",
			path = WT,
			loading = false,
			other_prs = {},
		})
		test.has(app.text "github-pr", "GitHub CLI not found")
		test.has(app.text "github-pr", "Try again")

		-- Merge error keeps the PR visible and shows the Open on GitHub fallback.
		local sample = test.json "providers/github-pr/published.json"
		sample.path = WT
		sample.error = "Pull request is blocked by merge queue."
		sample.merge_fallback = true
		app.host("github-pr", sample)
		local shown = app.text "github-pr"
		test.has(shown, "Pull request is blocked by merge queue.")
		test.has(shown, "Open on GitHub")

		-- Guarded mod rejects messages from untrusted windows.
		app.send("github-pr", { do_merge = { path = WT, number = 412 } }, "window-1")
		test.equal(#app.sent "github-pr", 0)
	end,

	["switching branches at the same worktree path clears merge confirmation and refreshes"] = function(test: PluginTest)
		local app = setup(test)
		app.topic("simple/chats", { current = "wt-chat", titles = {}, heard = 0 })
		app.sent "github-pr"

		local sample = test.json "providers/github-pr/published.json"
		sample.path = WT
		app.host("github-pr", sample)
		app.send("github-pr", { ask_merge = 412 })
		test.equal(app.state("github-pr").confirm_merge, 412)

		-- Switch branch on the exact same worktree path.
		app.host("projects", {
			projects = {
				{
					path = REPO,
					branch = "main",
					worktrees = {
						{ path = REPO, branch = "main" },
						{ path = WT, branch = "feat/second-branch" },
					},
				},
			},
		})
		test.equal(app.state("github-pr").confirm_merge, nil)
		local sent = app.sent "github-pr"
		test.equal(#sent, 1)
		test.equal(sent[1].inspect, WT)
		test.equal(sent[1].force, true)
		test.equal(sent[1].reset, true)
	end,
}
