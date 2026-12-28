local JUSTFILE = [=[
#!/usr/bin/env just
set shell := ["bash", "-c"]
version := "1"

# Run every check
ci: lint test
    cargo test

lint dir="a b" *args:
    x: y
needs name:
[private]
hidden:
_quiet:
]=]

local PACKAGE = [=[{ "name": "x", "packageManager": "pnpm@9.1.0", "config": { "scripts": "no" },
"scripts": { "dev": "vite --define '{\"a\": 1}'", "build:web": "vite build", "bad; rm": "x" },
"dependencies": { "react": "19" } }]=]

local function opened(test: PluginTest): PluginTestApp
	local app = test.open "moonframe"
	app.host("docs", { available = true, root = "/code/one" })
	return app
end

-- The answer to a read asked for the project `root`.
local function file(app: PluginTestApp, path: string, text: string, root: string?)
	app.answer("docs", { reply = root or "/code/one", action = "read", ok = true, path = path, text = text }, "tasks")
end

local function failed(app: PluginTestApp, path: string)
	app.answer("docs", { reply = "/code/one", action = "read", ok = false, path = path }, "tasks")
end

local function changed(app: PluginTestApp, path: string, version: string?)
	app.answer("docs", { changed = path, version = version, missing = if version then nil else true }, "tasks")
end

local function reads(app: PluginTestApp, path: string): boolean
	for _, msg in app.sent "docs" do
		if msg.read == path then
			return true
		end
	end
	return false
end

return {
	["a project's commands are read, and only those run"] = function(test: PluginTest)
		local app = opened(test)
		test.equal(reads(app, "justfile"), true)
		file(app, "justfile", JUSTFILE)
		file(app, "package.json", PACKAGE)
		file(app, "Makefile", "CC := gcc\n.PHONY: all\nall: a.o ## Build it\n\tcc\na.o: a.c\n%.o: %.c\n")
		local drawn = app.text "tasks"
		for _, there in { "ci | Run every check", "lint", "pnpm", "build:web | vite build", "all | Build it" } do
			test.has(drawn, there)
		end
		for _, absent in { "needs", "hidden", "_quiet", "version", "shell", "bad", "react", "CC", "PHONY", "%" } do
			test.lacks(drawn, absent)
		end

		app.sent "shell"
		app.send("tasks", { run = "build:web", kind = "package" })
		local line = "pnpm run build:web"
		test.equal(app.sent "shell", { { run = line, cwd = "/code/one", id = line } })
		-- Only what it read, whoever asks.
		app.send("tasks", { run = "rm -rf /", kind = "just" })
		test.equal(app.sent "shell", {})

		local run = { id = "1", owner = "tasks", command = line, cwd = "/code/one", status = "failed", text = "no vite" }
		app.host("shell", { available = true, runs = { run } })
		test.has(app.text "tasks", "no vite")
	end,
	["another project starts over"] = function(test: PluginTest)
		local app = opened(test)
		file(app, "justfile", JUSTFILE)
		app.sent "docs"
		app.host("docs", { available = true, root = "/code/two" })
		test.has(app.text "tasks", "No tasks")
		local asked = app.sent "docs"
		test.equal(#asked > 0, true)
		for _, msg in asked do
			test.equal(msg.root, "/code/two")
		end
		-- An answer still on its way from the first is not the second's.
		file(app, "justfile", JUSTFILE)
		test.has(app.text "tasks", "No tasks")
		file(app, "justfile", "deploy:\n", "/code/two")
		test.has(app.text "tasks", "deploy")
	end,
	["a file deleted and made again is read again"] = function(test: PluginTest)
		local app = opened(test)
		app.sent "docs"
		file(app, "package.json", [[{ "scripts": { "dev": "vite" } }]])
		test.has(app.text "tasks", "dev | vite")

		-- Deleting the file clears its commands; the failed read leaves no path held.
		changed(app, "package.json")
		test.equal(reads(app, "package.json"), true)
		failed(app, "package.json")
		test.has(app.text "tasks", "No tasks")

		-- Making it again triggers a read and brings its commands back.
		changed(app, "package.json", "2:30")
		test.equal(reads(app, "package.json"), true)
		file(app, "package.json", [[{ "scripts": { "dev": "vite", "check": "tsc" } }]])
		test.has(app.text "tasks", "check | tsc")

		-- A lower-precedence alias changing while `justfile` is held does not re-read,
		-- while making a higher-precedence file over `.justfile` does.
		file(app, "justfile", "ci:\n")
		app.sent "docs"
		changed(app, "Justfile", "3:10")
		test.equal(app.sent "docs", {})
		changed(app, "justfile")
		app.sent "docs"
		file(app, ".justfile", "fallback:\n")
		test.has(app.text "tasks", "fallback")
		changed(app, "justfile", "4:12")
		test.equal(reads(app, "justfile"), true)
		file(app, "justfile", "primary:\n")
		test.has(app.text "tasks", "primary")
		test.lacks(app.text "tasks", "fallback")
	end,
	["a failed read lets go of the file it was for"] = function(test: PluginTest)
		local app = opened(test)
		app.sent "docs"
		file(app, "justfile", "primary:\n")
		test.has(app.text "tasks", "primary")

		-- A failed read for another path leaves the held file intact.
		failed(app, ".justfile")
		test.has(app.text "tasks", "primary")

		-- One for the held path, with no `missing` before it, clears both its
		-- tasks and its path, so a lower-precedence file can load.
		failed(app, "justfile")
		test.has(app.text "tasks", "No tasks")
		app.sent "docs"
		changed(app, ".justfile", "2:10")
		test.equal(reads(app, ".justfile"), true)
		file(app, ".justfile", "fallback:\n")
		test.has(app.text "tasks", "fallback")
	end,
	["no other mod presses its buttons"] = function(test: PluginTest)
		local app = opened(test)
		file(app, "justfile", "ci:\n")
		app.sent "shell"
		local sent, problem = pcall(app.send, "tasks", { run = "ci", kind = "just" }, "explorer")
		test.equal(sent, false)
		test.has(tostring(problem), "guarded")
		test.equal(app.sent "shell", {})
	end,
}
