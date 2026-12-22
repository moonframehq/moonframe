-- Read-only lines of code with line numbers, in the mono font: a file, a
-- snippet, a log excerpt. Lines can be highlighted, numbering can start
-- anywhere, long lines are cut rather than wrapped, and it scrolls.

type Props = {
	text: string?,
	lines: { string }?,
	start: number?,
	highlight: { number }?,
	numbers: boolean?,
	path: string?,
	language: string?,
	height: number?,
	grow: boolean?,
	event: string?,
	to: string?,
	id: string?,
}

-- Past this many lines a view that scrolls is a `ui.list`, which builds only
-- the lines that show: a view holds at most 10,000 elements. Its long lines
-- are then cut at the edge rather than scrolled to.
local LIST_AFTER = 500
local LINE_HEIGHT = 20

-- What a file's extension says it is written in, for the grammars the host has.
local LANGUAGES: { [string]: string } = {
	bash = "bash", c = "c", cc = "cpp", cpp = "cpp", css = "css", go = "go", h = "c", hpp = "cpp",
	htm = "html", html = "html", java = "java", js = "javascript", json = "json", jsx = "javascript",
	lua = "lua", luau = "lua", mjs = "javascript", py = "python", rb = "ruby", rs = "rust", sh = "bash",
	sql = "sql", swift = "swift", toml = "toml", ts = "typescript", tsx = "tsx", yaml = "yaml",
	yml = "yaml", zsh = "bash",
}

local function language_of(path: string?): string?
	local extension = path and string.match(path, "%.(%w+)$")
	return if extension then LANGUAGES[string.lower(extension)] else nil
end

-- Like conversation-list, keep two windows per builder per VM. Only wrap
-- private, pure builders of small fresh trees. Never wrap a supplied row
-- callback. Read the source each time and pass ALL dependencies as values.
local function pure_rows<T...>(build: (T...) -> Element)
	local WINDOW, MAX_BYTES = 64, 4096
	type Entry = { args: { [number]: any, n: number }, tree: Element? }
	type Window = { [string]: { [number]: Entry } }
	local current: Window = {}
	local previous: Window = {}
	local calls = 0
	local caller_probe: StackProps = {}

	local function seal(tree: unknown)
		if type(tree) == "table" then
			for _, child in tree do
				seal(child)
			end
			table.freeze(tree)
		end
	end

	local function release(list: string)
		current[list], previous[list] = nil, nil
	end

	-- A hit compares directly against the private scalar pack. Count nil
	-- arguments too, including any between syntax and the destination.
	local function same(entry: Entry, ...: any): boolean
		local args = entry.args
		if args.n ~= select("#", ...) then
			return false
		end
		for i = 1, args.n do
			if args[i] ~= select(i, ...) then
				return false
			end
		end
		return true
	end

	local function snapshot(list: string, ...: any): Entry?
		if select("#", ...) > 16 then
			return nil
		end
		local args = table.pack(...)
		local bytes = #list
		for i = 1, args.n do
			local value = args[i]
			local kind = type(value)
			if kind == "string" then
				bytes += #(value :: string)
			elseif kind ~= "nil" and kind ~= "number" and kind ~= "boolean" then
				return nil
			end
		end
		return if bytes <= MAX_BYTES then { args = args } else nil
	end

	local function draw(list: string, index: number, ...: T...): Element
		if type(list) ~= "string" or #list > MAX_BYTES or type(index) ~= "number" or index ~= index then
			return build(...)
		end
		if calls == WINDOW then
			previous, current = current, previous
			table.clear(current)
			calls = 0
		end
		calls += 1
		local rows = current[list]
		if not rows then
			rows = {}
			current[list] = rows
		end
		local old = previous[list]
		local entry = rows[index] or (old and old[index])
		-- Churn pays only for snapshots. On the first repeat seal a new
		-- tree, never the mutable one already returned to the caller.
		if not entry or not same(entry, ...) then
			rows[index] = snapshot(list, ...)
			return build(...)
		end
		rows[index] = entry
		if entry.tree then
			-- The same callback can be called by the host and by a mod.
			-- ui.row refreshes __line on this private scratch table each
			-- time. A mod needs a writable tree with its own source lines.
			local caller = ui.row(caller_probe) :: Element & { __line: number? }
			if caller.__line ~= nil then
				return build(...)
			end
			return entry.tree
		end
		local tree = build(...)
		-- A mod invoking the callback itself supplies a source location.
		-- Never carry that caller's diagnostic line into a host draw.
		if (tree :: Element & { __line: number? }).__line == nil then
			seal(tree)
			entry.tree = tree
		end
		return tree
	end
	return draw, release
end

local function line(
	text: string, number: number, highlight: boolean?, digits: number, numbers: boolean,
	syntax: string?, event: string?, to: string?, listed: boolean
): Element
	local classes = { "code-view-line" }
	if highlight then
		table.insert(classes, "code-view-highlight")
	end
	return ui.row {
		class = classes,
		shrink = false,
		align = "center",
		height = if listed then LINE_HEIGHT else nil,
		msg = if event then { [event] = number } else nil,
		to = to,
		numbers and ui.row {
			class = "code-view-gutter",
			width = digits * 9 + 22,
			justify = "end",
			ui.text { tostring(number), class = "code-view-number" },
		},
		ui.text { if text == "" then " " else text, class = "code-view-text", wrap = false, syntax = syntax },
	}
end

local listed_line, release_lines = pure_rows(line)

return component {
	title = "Code View",
	category = "Data",
	icon = "file-text",
	description = "Read-only mono lines, colored by language, with line numbers, highlighted lines, a start line and an optional path header; no wrapping; scrolls.",
	when = "Show code or a log read-only: a file at a line, a snippet in a comment, a test's output. For changes use `diff-view`; for a live shell use `terminal`.",
	props = {
		["text"] = "the code; split into lines on \\n",
		["lines"] = "the lines instead of `text`",
		["start"] = "number of the first line (default 1)",
		["highlight"] = "line numbers to highlight",
		["numbers"] = "false hides line numbers",
		["path"] = "a header with the file path",
		["language"] = "color the code as this language (\"rust\", \"lua\"); the extension of `path` when unset. A line at a time, so a block comment over several lines colors only where it shows it",
		["height"] = "pixels: scrolls within it",
		["grow"] = "fill the parent and scroll",
		["event"] = "line click message key: sends { [event] = line number } (no click without it)",
		["to"] = "the mod to send it to",
		["id"] = "names the list a long scrolling view becomes (default \"code-view\"); two long views in one mod need two",
	},
	styles = {
		[".code-view"] = { gap = 0, border = "all", border_color = "border", radius = 8, background = "background" },
		[".code-view-header"] = {
			padding = { 6, 10 },
			gap = 6,
			border = "bottom",
			border_color = "border",
			background = "muted-foreground/8",
		},
		[".code-view-path"] = { font = "mono", size = "small", weight = "medium" },
		[".code-view-header-icon"] = { size = "small", color = "muted-foreground" },
		[".code-view-body"] = { gap = 0, padding = { 6, 0 } },
		[".code-view-line"] = { gap = 0 },
		[".code-view-line:hover"] = { background = "list-hover" },
		[".code-view-highlight"] = { background = "warning/14" },
		[".code-view-gutter"] = { padding = { 0, 12, 0, 8 } },
		[".code-view-number"] = { font = "mono", size = "small", color = "muted-foreground/60" },
		[".code-view-text"] = { font = "mono", size = "small" },
	},
	usage = [[local code_view = use "code-view"

code_view {
	path = "src/ledger.rs", start = 24, highlight = { 26, 27 }, height = 230,
	text = state.source, -- or lines = { "impl Book {", ... }
}]],
	example = {
		path = "src/ledger.rs",
		start = 24,
		highlight = { 26, 27 },
		height = 230,
		text = "impl Book {\n    /// Balance per currency; amounts in different currencies never mix.\n    pub fn balances(&self) -> HashMap<Currency, i64> {\n        let mut totals = HashMap::new();\n        for posting in &self.entries {\n            *totals.entry(posting.currency).or_default() += posting.cents;\n        }\n        totals\n    }\n}",
	},

	build = function(props: Props)
		local lines: { string } = props.lines or string.split(props.text or "", "\n")
		local start = props.start or 1
		local highlighted = {}
		local highlight: { number } = props.highlight or {}
		for _, line in highlight do
			highlighted[line] = true
		end
		local digits = #tostring(start + #lines - 1)
		local scrolls = props.height ~= nil or props.grow == true
		local listed = scrolls and #lines > LIST_AFTER

		local syntax = props.language or language_of(props.path)

		local id = props.id or "code-view"
		if not listed and type(id) == "string" then
			release_lines(id)
		end
		local function draw(index: number)
			local text = lines[index]
			local number = start + index - 1
			if listed then
				return listed_line(id, index, text, number, highlighted[number], digits,
					props.numbers ~= false, syntax, props.event, props.to, true)
			end
			return line(text, number, highlighted[number], digits, props.numbers ~= false,
				syntax, props.event, props.to, false)
		end

		local body
		if listed then
			body = ui.list {
				id = id,
				class = "code-view-body",
				height = props.height,
				grow = props.grow,
				count = #lines,
				row_height = LINE_HEIGHT,
				row = draw,
			}
		else
			local rows = table.create<<Element>>(#lines)
			for index = 1, #lines do
				rows[index] = draw(index)
			end
			body = ui.column {
				class = "code-view-body",
				height = props.height,
				grow = props.grow,
				scroll = if scrolls then "both" else false,
				table.unpack(rows),
			}
		end
		return ui.column {
			class = "code-view",
			grow = props.grow,
			props.path and ui.row {
				class = "code-view-header",
				shrink = false,
				align = "center",
				ui.icon { name = "file", class = "code-view-header-icon" },
				ui.text { props.path, class = "code-view-path", truncate = true },
			},
			body,
		}
	end,
}
