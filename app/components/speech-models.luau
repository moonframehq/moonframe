-- The models that hear and read on this computer: what each is, a button to
-- fetch it, how far that is, and one to delete it. The `speech` and `voice`
-- providers say which there are and do the work; which the user picks is the
-- mod's own business.

local progress = use "progress"
local settings_row = use "settings-row"

type Props = {
	id: string?,
	engines: { any }?,
	voices: { any }?,
	listen: string?,
	speak: string?,
	to: string,
	asked: any,
	compact: boolean?,
	together: boolean?,
}

type State = {
	-- The model whose Delete was pressed once.
	sure: string?,
}

type Row = {
	key: string,
	title: string,
	kind: string,
	model: any,
	-- What to ask the provider for.
	ask: any,
	picked: boolean,
}

-- What each kind is, and the licence asking for it accepts.
local ABOUT: { [string]: { name: string, text: string, licence: string, url: string } } = {
	parakeet = {
		name = "Parakeet",
		text = "By NVIDIA. Hears 25 European languages and finds which by itself; about 800 MB of memory while in use.",
		licence = "CC BY 4.0",
		url = "https://huggingface.co/nvidia/parakeet-tdt-0.6b-v3",
	},
	tinyasr = {
		name = "TinyASR",
		text = "By Telegram. Hears one language at a time, with a few more mistakes; about 120 MB of memory while in use.",
		licence = "Apache 2.0",
		url = "https://huggingface.co/TelegramMessenger/TinyASR",
	},
	["local"] = {
		name = "Supertonic",
		text = "By Supertone. Reads answers aloud in 31 languages. Its licence has rules on use, such as not imitating someone who did not agree to it.",
		licence = "OpenRAIL-M",
		url = "https://huggingface.co/Supertone/supertonic-3/blob/main/LICENSE",
	},
}

local function size(bytes: number): string
	return if bytes >= 1e9 then string.format("%.1f GB", bytes / 1e9) else string.format("%d MB", math.ceil(bytes / 1e6))
end

-- The names of the languages that share `pack`.
local function sharing(languages: { any }, pack: string?): string
	local names = {}
	for _, language in languages do
		if language.pack == pack then
			table.insert(names, language.name)
		end
	end
	return table.concat(names, ", ")
end

local function named(kind: string, title: string): string
	return if ABOUT[kind] then ABOUT[kind].name else title
end

-- The models picked, then the others that take up room.
local function rows(props: Props): { Row }
	local picked: { Row }, others: { Row } = {}, {}
	local function add(row: Row)
		if row.picked then
			table.insert(picked, row)
		elseif not props.compact and row.model.state ~= "missing" then
			table.insert(others, row)
		end
	end
	for _, engine in props.engines or {} do
		local mine, name = engine.name == props.listen, named(engine.kind, engine.title)
		if engine.model and not engine.languages then
			add { key = engine.name, title = name, kind = engine.kind, model = engine.model, ask = { listen = engine.name }, picked = mine }
		elseif engine.model then
			local now, seen = nil, {}
			for _, language in engine.languages do
				if language.id == engine.language then
					now = language.pack
				end
			end
			if now then
				seen[now] = true
				add { key = `{engine.name} {now}`, title = `{name}: {sharing(engine.languages, now)}`, kind = engine.kind, model = engine.model, ask = { listen = engine.name, language = engine.language }, picked = mine }
			end
			for _, language in engine.languages do
				if (language.ready or language.model) and not seen[language.pack] then
					seen[language.pack] = true
					add { key = `{engine.name} {language.pack}`, title = `{name}: {sharing(engine.languages, language.pack)}`, kind = engine.kind, model = language.model or { state = "ready", size = language.size }, ask = { listen = engine.name, language = language.id }, picked = false }
				end
			end
		end
	end
	for _, voice in props.voices or {} do
		if voice.model then
			add { key = `voice {voice.name}`, title = named(voice.kind, voice.title), kind = voice.kind, model = voice.model, ask = { speak = voice.name }, picked = voice.name == props.speak }
		end
	end
	return table.move(others, 1, #others, #picked + 1, picked)
end

local function control(row: Row, sure: boolean, compact: boolean): any
	local model = row.model
	-- Of several, only those not there yet are fetched.
	local bytes = model.left or model.size or 0
	if model.state == "downloading" then
		return progress { label = "Downloading", value = (model.percent or 0) / 100, width = if compact then 300 else 200 }
	elseif model.state == "ready" then
		return ui.button { if sure then "Delete It" else "Delete…", small = true, variant = if sure then "danger" else "outline", msg = { delete = row.key, ask = row.ask } }
	end
	return ui.button { if model.error then "Try Again" else `Accept and Download {size(bytes)}`, icon = "download", small = true, variant = "primary", msg = { fetch = row.ask } }
end

-- Several fetched as one: a button, or how far they are together.
local function joined(list: { Row }): Row
	local all: Row = { key = "all", title = "", kind = "", model = { state = "ready", size = 0, left = 0, percent = 0 }, ask = {}, picked = true }
	local done = 0
	for _, row in list do
		local model = row.model
		for key, name in row.ask do
			all.ask[key] = name
		end
		all.model.size += model.size
		if model.state ~= "ready" then
			all.model.left += model.size
		end
		done += model.size * (if model.state == "ready" then 100 else model.percent or 0) / 100
		all.model.error = all.model.error or model.error
		if model.state == "downloading" then
			all.model.state = "downloading"
		elseif model.state ~= "ready" and all.model.state == "ready" then
			all.model.state = "missing"
		end
	end
	all.model.percent = if all.model.size > 0 then math.floor(100 * done / all.model.size) else 0
	return all
end

local function licences(list: { Row }): any
	local line: any = { gap = "small", align = "center", wrap = true }
	for _, row in list do
		local about = ABOUT[row.kind]
		if about then
			table.insert(line, ui.button { `{about.name}: {about.licence}`, small = true, variant = "ghost", tooltip = "Read its licence", to = "app:open", msg = about.url })
		end
	end
	table.insert(line, ui.spacer())
	return ui.row(line)
end

return component {
	title = "Speech models",
	category = "Forms",
	icon = "cpu",
	description = "The speech models that run on this computer: download each with its size and licence, see how far it is, delete it.",
	when = "A settings page or first-run panel for dictation or a voice, beside the pickers of what hears and reads. The mod must be in `managers` of the provider named in `to`. For the mic itself use `dictation`.",
	props = {
		["id"] = "one per list in a mod; default \"speech-models\"",
		["engines"] = "`app.speech.engines` or `app.voice.engines`; those without a `model` are left out",
		["voices"] = "`app.voice.voices`, for the ones that read",
		["listen"] = "the engine picked: shown first, and even before it is downloaded",
		["speak"] = "the voice picked, likewise",
		["to"] = "what fetches them: the `speech` or `voice` provider, written as `provider:` and its name",
		["asked"] = "sent to the mod as a download is asked for, to pick what it is for",
		["compact"] = "only the button or progress, and the licences, for a panel that explains the rest",
		["together"] = "with `compact`, one button for all of them",
	},
	styles = {
		[".speech-models-error"] = { padding = { 0, 0, 10, 0 } },
	},
	example = {
		to = "preview",
		listen = "tinyasr",
		speak = "local",
		engines = {
			{ name = "parakeet", title = "Parakeet", kind = "parakeet", model = { state = "ready", percent = 100, size = 739508576 } },
			{ name = "tinyasr", title = "TinyASR", kind = "tinyasr", model = { state = "missing", percent = 0, size = 34211454 }, language = "fr", languages = { { id = "fr", name = "Français", pack = "fr-de", ready = false, size = 34211454 }, { id = "de", name = "Deutsch", pack = "fr-de", ready = false, size = 34211454 } } },
		},
		voices = { { name = "local", title = "Supertonic", kind = "local", model = { state = "downloading", percent = 40, size = 401276744 } } },
	},

	init = function(): State
		return { sure = nil }
	end,

	update = function(state: State, msg: any, props: Props): (State?, { any }?)
		if type(msg) ~= "table" then
			return nil, nil
		elseif msg.fetch then
			local sends: { any } = {}
			if props.asked ~= nil then
				table.insert(sends, { to = "parent", msg = props.asked })
			end
			table.insert(sends, { to = props.to, msg = { download = msg.fetch } })
			return state, sends
		elseif msg.delete then
			if state.sure ~= msg.delete then
				state.sure = msg.delete
				return state, {}
			end
			state.sure = nil
			return state, { { to = props.to, msg = { remove = msg.ask } } }
		end
		return nil, nil
	end,

	build = function(props: Props, state: State): any
		local list = rows(props)
		-- Its own height in a page that scrolls, not what the page has left.
		local column: any = { gap = if props.compact then "small" else "none", shrink = false }
		if props.compact then
			for _, row in if props.together then { joined(list) } else list do
				if row.model.error then
					table.insert(column, ui.text { row.model.error, size = "small", tone = "danger", wrap = true })
				end
				table.insert(column, ui.row { control(row, state.sure == row.key, true), ui.spacer() })
			end
			table.insert(column, licences(list))
			return ui.column(column)
		end
		for _, row in list do
			local about = ABOUT[row.kind]
			table.insert(
				column,
				settings_row {
					title = row.title,
					description = if about then about.text else nil,
					border = if row.model.error then false else nil,
					about and ui.button { about.licence, small = true, variant = "ghost", tooltip = "Read its licence", to = "app:open", msg = about.url },
					control(row, state.sure == row.key, false),
				}
			)
			if row.model.error then
				table.insert(column, ui.text { row.model.error, class = "speech-models-error", size = "small", tone = "danger", wrap = true })
			end
		end
		return ui.column(column)
	end,
}
