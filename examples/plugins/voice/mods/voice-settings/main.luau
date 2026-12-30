-- Voice's page in Settings: what hears the user, what reads the answers and
-- how, and the models for doing both on this computer. The `voice` provider
-- keeps what is picked; the mic itself is in each chat's message box.

local dropdown = use "dropdown"
local picker = use "picker"
local settings_row = use "settings-row"
local slider = use "slider"
local speech_models = use "speech-models"
local switch = use "switch"

type State = {
	-- The menu that shows: listen, hears, speak, voice or language.
	menu: string,
	-- What is typed to find a language, and the row the arrows are on.
	query: string,
	highlighted: string?,
	-- A slider as it is dragged: kept only once let go.
	speed: number?,
	pause: number?,
	-- A speech server being typed: its address, and its key's variable.
	address: string,
	key: string,
	-- The address last sent to be added, until another is typed.
	sent: string?,
}

local PROVIDER = "provider:voice"

local function tell(msg: any): any
	return { to = PROVIDER, msg = msg }
end

local function find(list: { any }, name: string?): any
	for _, item in list do
		if (item.id or item.name) == name then
			return item
		end
	end
	return nil
end

-- A menu of `list`, the ones that need something greyed out but for those
-- whose model this page downloads.
local function pick(state: State, kind: string, list: { any }, selected: string?): any
	local options = {}
	for _, item in list do
		local ready = item.ready ~= false or item.model ~= nil
		table.insert(options, {
			id = item.id or item.name,
			label = item.title or item.name,
			detail = if not ready then item.reason elseif item.remote then "Online" else nil,
			disabled = not ready,
		})
	end
	local found = find(list, selected)
	return dropdown {
		open = state.menu == kind,
		value = found and (found.title or found.name) or selected,
		options = options,
		selected = selected,
		toggle = { menu = if state.menu == kind then "" else kind },
		dismiss = { menu = "" },
		event = kind,
		width = 330,
		max_height = 320,
		align = "end",
	}
end

-- The languages a recognizer is told, too many for a menu with no search.
local function hears(state: State, hearer: any): any
	local open = state.menu == "hears"
	local options = {}
	for _, language in if open then hearer.languages else {} do
		table.insert(options, { id = language.id, label = language.name, detail = if language.ready then "Downloaded" else nil })
	end
	local found = find(hearer.languages, hearer.language)
	local toggle = { menu = if open then "" else "hears" }
	return picker {
		id = "hears",
		open = open,
		options = options,
		selected = hearer.language,
		query = state.query,
		search = { find = "hears" },
		highlighted = state.highlighted,
		toggle = toggle,
		dismiss = { menu = "" },
		event = "hears",
		empty = "No language of that name",
		width = 330,
		align = "end",
		trigger = dropdown { options = {}, value = if found then found.name else hearer.language, toggle = toggle, dismiss = { menu = "" } },
	}
end

-- What the one picked needs, or where what it hears or reads goes.
local function about(item: any, plain: string, away: string): string
	if item == nil then
		return plain
	elseif item.reason and not item.model then
		return item.reason
	end
	return if item.remote then away else plain
end

-- The speech servers of the user's own, what each does, and adding one.
local function servers_part(voice: any, state: State): any
	local rows: any = { gap = "none" }
	for _, server in voice.servers or {} do
		local does = {}
		if #server.hears > 0 then
			table.insert(does, `Hears with {table.concat(server.hears, ", ")}`)
		end
		if #server.reads > 0 then
			table.insert(does, `Reads with {table.concat(server.reads, ", ")}`)
		end
		table.insert(rows, settings_row {
			title = server.address,
			description = table.concat(does, ". "),
			border = false,
			ui.button { "Remove", small = true, variant = "outline", msg = { forget = server.address } },
		})
	end
	-- One at a time: Enter waits for a look to end, as the button does.
	local add = if voice.finding == true or string.match(state.address, "%S") == nil then nil else { add = true }
	return ui.column {
		class = "voice-settings-servers",
		gap = "small",
		settings_row {
			title = "Your own servers",
			description = "Any with OpenAI's speech requests, such as Voxtral on vLLM, Speaches, LocalAI or Kokoro, or a Coqui one. It is asked what it has, and what it has joins the lists above.",
			reason = voice.server_error,
			border = false,
			ui.button { if voice.finding then "Looking…" else "Find on This Computer", icon = "search", small = true, variant = "outline", disabled = voice.finding == true, msg = "find" },
		},
		ui.column(rows),
		ui.row {
			gap = "small",
			align = "center",
			ui.input { id = "server-address", grow = true, value = state.address, placeholder = "localhost:8000 or https://…", change = { typed = "address" }, submit = add },
			ui.input { id = "server-key", width = 190, value = state.key, placeholder = "VOICE_… key, if any", change = { typed = "key" }, submit = add },
			ui.button { "Add", small = true, variant = "outline", disabled = add == nil, msg = add },
		},
	}
end

local PICKS = { "listen", "hears", "speak", "voice", "language" }

return mod<<State>> {
	region = "settings",
	title = "Voice",
	guarded = true,
	styles = {
		[".voice-settings"] = { padding = { 12, 24 }, gap = 0 },
		[".voice-settings-servers"] = { padding = { 0, 0, 12, 0 } },
	},

	init = function()
		return { menu = "", query = "", highlighted = nil, speed = nil, pause = nil, address = "", key = "" }, { tell { refresh = true } }
	end,

	update = function(state, msg)
		if msg == "sample" then
			return state, { tell { sample = true } }
		elseif msg == "find" then
			return state, { tell { server = { find = true } } }
		elseif type(msg) ~= "table" then
			return state
		elseif msg.forget then
			return state, { tell { server = { remove = msg.forget } } }
		elseif msg.typed then
			if msg.typed == "key" then
				state.key = msg.value
				return state
			end
			-- The key goes with the address it was sent with, whether that one
			-- was added, failed or is still asked: never on to another.
			if state.sent ~= nil and state.sent ~= msg.value then
				state.key, state.sent = "", nil
			end
			state.address = msg.value
			return state
		elseif msg.reply == "voice" then
			if msg.action == "server" and msg.ok and state.sent == msg.add then
				state.address, state.key, state.sent = "", "", nil
			end
			return state
		elseif msg.add then
			if string.match(state.address, "%S") == nil then
				return state
			end
			state.sent = state.address
			return state, { tell { server = { add = state.address, key_env = if state.key ~= "" then state.key else nil } } }
		elseif msg.menu then
			state.menu, state.query, state.highlighted = msg.menu, "", nil
		elseif msg.find then
			state.query, state.highlighted = msg.value, nil
			return state
		elseif msg.highlight then
			state.highlighted = msg.highlight
			return state
		elseif msg.interrupt ~= nil then
			return state, { tell { use = { interrupt = msg.interrupt } } }
		elseif msg.speed then
			state.speed = if msg.phase then msg.value else nil
			return state, if msg.phase == "up" or not msg.phase then { tell { use = { speed = msg.value } } } else {}
		elseif msg.pause then
			state.pause = if msg.phase then msg.value else nil
			return state, if msg.phase == "up" or not msg.phase then { tell { use = { pause = msg.value } } } else {}
		end
		for _, key in PICKS do
			if type(msg[key]) == "string" then
				state.menu = ""
				local sends = { tell { use = { [key] = msg[key] } } }
				-- A voice is picked by ear.
				if key == "voice" then
					table.insert(sends, tell { sample = true })
				end
				return state, sends
			end
		end
		return state
	end,

	view = function(state, app)
		local voice = app.voice
		if not voice then
			return ui.column { class = "voice-settings", ui.text { "This build has no voice.", tone = "muted" } }
		end
		local hearer = find(voice.engines, voice.listen)
		local reader = find(voice.voices, voice.speak)
		local reads = (reader and reader.voices) or {}
		local speed, pause = state.speed or voice.speed, state.pause or voice.pause
		return ui.column {
			class = "voice-settings",
			grow = true,
			scroll = true,
			voice.error and ui.text { voice.error, size = "small", tone = "danger", wrap = true },
			settings_row {
				title = "Hears you",
				description = about(hearer, "Your voice stays on this computer.", "Your voice goes to this service, with your key."),
				pick(state, "listen", voice.engines, voice.listen),
			},
			hearer and hearer.languages and settings_row {
				title = "You speak",
				description = "This recognizer hears one language at a time. Another may need a download of its own.",
				hears(state, hearer),
			},
			settings_row {
				title = "Reads the answers",
				description = about(reader, "What is read stays on this computer.", "Each answer goes to this service, with your key."),
				pick(state, "speak", voice.voices, voice.speak),
			},
			#reads > 0 and settings_row {
				title = "Voice",
				ui.button { icon = if voice.sampling then "volume-2" else "play", small = true, variant = "ghost", tooltip = "Hear it", disabled = not (reader and reader.ready), msg = "sample" },
				pick(state, "voice", reads, voice.voice),
			},
			settings_row {
				title = "Language",
				description = "What answers are written and read in.",
				pick(state, "language", voice.languages, voice.language),
			},
			settings_row {
				title = "Speed",
				slider { value = speed, min = 0.5, max = 2, step = 0.1, decimals = 1, unit = "×", default = 1, change = { speed = true } },
			},
			settings_row {
				title = "Pause that ends what you say",
				description = "Longer leaves you time to think, shorter answers sooner.",
				slider { value = pause, min = 0.3, max = 3, step = 0.1, decimals = 1, unit = " s", default = 0.9, change = { pause = true } },
			},
			settings_row {
				title = "Talk over an answer",
				description = "Listens while it reads, and stops as you speak. Wear headphones: through the speakers it hears itself.",
				switch { on = voice.interrupt == true, msg = { interrupt = not voice.interrupt } },
			},
			servers_part(voice, state),
			speech_models { id = "models", engines = voice.engines, voices = voice.voices, listen = voice.listen, speak = voice.speak, to = PROVIDER },
			ui.text { "A service needs its key in Settings, Environment: GROQ_API_KEY, OPENAI_API_KEY, DEEPGRAM_API_KEY, ELEVENLABS_API_KEY, MISTRAL_API_KEY, GOOGLE_API_KEY, GEMINI_API_KEY or OPENROUTER_API_KEY.", size = "small", tone = "muted", wrap = true },
		}
	end,
}
