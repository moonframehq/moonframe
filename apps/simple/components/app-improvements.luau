-- Changes worth asking for in an app the user already has. Those whose `terms`
-- are in the app's name come first; the rest suit any window.

type Improvement = { id: string, title: string, icon: string, prompt: string, terms: string? }

local improvements: { Improvement } = {
	{ id = "budget", title = "Add a budget", icon = "wallet", prompt = "Add a budget to this app: what each item or day costs, with a total.", terms = "trip travel weekend holiday vacation plan event wedding move project" },
	{ id = "weather", title = "Add the weather", icon = "cloud-sun", prompt = "Show the weather for the days and places in this app.", terms = "trip travel weekend holiday morning day week run training garden" },
	{ id = "owners", title = "Show who does what", icon = "users", prompt = "Give each item in this app an owner, and show who has too much to do.", terms = "board project launch task team sprint roadmap kanban issue" },
	{ id = "deadlines", title = "Add due dates", icon = "calendar", prompt = "Add due dates to this app, and put what is late or due soon first.", terms = "board project launch task todo checklist list goal study invoice" },
	{ id = "chart", title = "Add a chart", icon = "chart-column", prompt = "Add a chart to this app that shows how its numbers change over time.", terms = "sales expense money budget hours time habit health weight tracker metric report" },
	{ id = "search", title = "Make it easy to search", icon = "search", prompt = "Add a search box and filters to this app for what it lists." },
	{ id = "keyboard", title = "Add keyboard shortcuts", icon = "keyboard", prompt = "Let me do the common actions in this app from the keyboard, and show me the keys." },
	{ id = "look", title = "Polish the look", icon = "palette", prompt = "Polish how this app looks: spacing, type and colors, in light and dark. Keep what it does as it is." },
	{ id = "small", title = "Fit a small window", icon = "minimize-2", prompt = "Make this app work well in a narrow window too." },
	{ id = "undo", title = "Add undo", icon = "undo-2", prompt = "Let me undo my last changes in this app." },
	{ id = "export", title = "Export it", icon = "share", prompt = "Let me copy what this app shows as text I can paste somewhere else." },
	{ id = "review", title = "Ask what to improve", icon = "sparkles", prompt = "Look at this app and suggest three improvements. Tell me about them and wait for my pick before you change anything." },
}

-- What is between spaces, small and without punctuation, in any script: `%w`
-- is only the letters of English.
local function words_of(text: string): { string }
	local words: { string } = {}
	for word in string.gmatch(string.lower(text), "[^%s%p]+") do
		table.insert(words, word)
	end
	return words
end

-- "Boards" is a board too.
local function single(word: string): string
	return if #word > 3 then (string.gsub(word, "s$", "")) else word
end

-- The words each suits, by its place in the list.
local suited: { { [string]: boolean } } = {}
for at, one in improvements do
	suited[at] = {}
	for _, word in words_of(one.terms or "") do
		suited[at][single(word)] = true
	end
end

local function suits(at: number, name: { string }): boolean
	for _, word in name do
		if suited[at][single(word)] then
			return true
		end
	end
	return false
end

local function has_all(one: Improvement, words: { string }): boolean
	local text = string.lower(`{one.title} {one.prompt} {one.terms or ""}`)
	for _, word in words do
		if not string.find(text, word, 1, true) then
			return false
		end
	end
	return true
end

local function list(name: string, query: string): { Improvement }
	local asked, named = words_of(query), words_of(name)
	-- Something typed that has no word finds nothing, rather than everything.
	if #asked == 0 and string.find(query, "%S") then
		return {}
	end
	local first: { Improvement }, rest: { Improvement } = {}, {}
	for at, one in improvements do
		if has_all(one, asked) then
			table.insert(if suits(at, named) then first else rest, one)
		end
	end
	return table.move(rest, 1, #rest, #first + 1, first)
end

return component {
	title = "App Improvements",
	category = "Simple",
	icon = "wand-sparkles",
	description = "Ideas for changing an app the user already made, those that suit it first; it draws nothing.",
	when = "Simple's `improve-picker` only.",
	props = {
		["name"] = "what the app is called",
		["query"] = "words every idea has to have; empty for all",
	},
	example = {},

	build = function(props: { name: string?, query: string? }): any
		if not props.name then
			return ui.text { improvements[1].prompt, tone = "muted", wrap = true }
		end
		return list(props.name, props.query or "")
	end,
}
