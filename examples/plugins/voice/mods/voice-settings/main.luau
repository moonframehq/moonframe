-- Voice's page in Settings: what hears the user, what reads the answers and
-- how, and the models for doing both on this computer. The `voice` provider
-- keeps what is picked; the mic itself is in each chat's message box.

local dropdown = use "dropdown"
local progress = use "progress"
local settings_row = use "settings-row"
local slider = use "slider"
local switch = use "switch"

type State = {
	-- The menu that shows: listen, speak, voice or language.
	menu: string,
	-- A slider as it is dragged: kept only once let go.
	speed: number?,
	pause: number?,
	-- Delete Models was pressed once.
	sure: boolean,
	-- A speech server being typed: its address, and its key's variable.
	address: string,
	key: string,
	-- The address last added, until another is typed: once it was, both fields
	-- let go of theirs.
	added: string?,
}

local PROVIDER = "provider:voice"
local PARAKEET = "https://huggingface.co/nvidia/parakeet-tdt-0.6b-v3"
local SUPERTONIC = "https://huggingface.co/Supertone/supertonic-3/blob/main/LICENSE"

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

-- A menu of `list`, the ones that need something greyed out but for `local`,
-- which this page downloads.
local function pick(state: State, kind: string, list: { any }, selected: string?): any
	local options = {}
	for _, item in list do
		local ready = item.ready ~= false or item.name == "local"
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

-- What the one picked needs, or where what it hears or reads goes.
local function about(item: any, plain: string, away: string): string
	if item == nil then
		return plain
	elseif item.reason and item.name ~= "local" then
		return item.reason
	end
	return if item.remote then away else plain
end

local function models_row(voice: any, state: State): any
	local models = voice.models or {}
	local size = if (models.size or 0) > 0 then string.format("%.1f GB", models.size / 1e9) else "1.1 GB"
	local control: any
	if models.state == "downloading" then
		control = progress { label = "Downloading", value = (models.percent or 0) / 100, width = 200 }
	elseif models.state == "ready" then
		control = ui.button { if state.sure then "Delete Them" else "Delete…", small = true, variant = if state.sure then "danger" else "outline", msg = "remove" }
	else
		control = ui.button { if models.error then "Try Again" else `Accept and Download {size}`, icon = "download", small = true, variant = "primary", msg = "download" }
	end
	return ui.column {
		gap = "none",
		settings_row {
			title = "Models on this computer",
			description = "Parakeet by NVIDIA hears 25 European languages; Supertonic by Supertone reads in 31. They are free, need no key, and run on the processor: about 1.2 GB of memory while you talk, given back ten minutes after.",
			reason = models.error,
			border = false,
			control,
		},
		ui.column {
			class = "voice-settings-licence",
			gap = "small",
			ui.text { "Parakeet: CC BY 4.0. Supertonic: OpenRAIL-M, which has rules on use, such as not imitating someone who did not agree to it.", size = "small", tone = "muted", wrap = true },
			ui.row {
				gap = "small",
				ui.button { "Parakeet's Page", small = true, variant = "outline", to = "app:open", msg = PARAKEET },
				ui.button { "Supertonic's Licence", small = true, variant = "outline", to = "app:open", msg = SUPERTONIC },
				ui.spacer(),
			},
		},
	}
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
	-- One that failed stays, to be mended.
	local done = state.added == state.address and not voice.finding and not voice.server_error
	-- What is typed after an add, even before it ends, is the next server: the
	-- key goes with the address, never on to that one.
	local fresh = state.added ~= nil and not voice.server_error
	local address = if done then "" else state.address
	local key = if done then "" else state.key
	local add = { add = address, key = key }
	local typed = string.match(address, "%S") ~= nil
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
			ui.input { id = "server-address", grow = true, value = address, placeholder = "localhost:8000 or https://…", change = { typed = "address", fresh = fresh }, submit = add },
			ui.input { id = "server-key", width = 190, value = key, placeholder = "VOICE_… key, if any", change = { typed = "key", fresh = fresh }, submit = add },
			ui.button { "Add", small = true, variant = "outline", disabled = voice.finding == true or not typed, msg = add },
		},
	}
end

local PICKS = { "listen", "speak", "voice", "language" }

return mod<<State>> {
	region = "settings",
	title = "Voice",
	guarded = true,
	styles = {
		[".voice-settings"] = { padding = { 12, 24 }, gap = 0 },
		[".voice-settings-servers"] = { padding = { 0, 0, 12, 0 } },
		[".voice-settings-licence"] = { padding = { 0, 0, 10, 0 } },
	},

	init = function()
		return { menu = "", speed = nil, pause = nil, sure = false, address = "", key = "" }, { tell { refresh = true } }
	end,

	update = function(state, msg)
		if msg == "download" then
			return state, { tell { download = true } }
		elseif msg == "sample" then
			return state, { tell { sample = true } }
		elseif msg == "find" then
			return state, { tell { server = { find = true } } }
		elseif msg == "remove" then
			local sure = state.sure
			state.sure = not sure
			return state, if sure then { tell { remove = true } } else {}
		elseif type(msg) ~= "table" then
			return state
		elseif msg.forget then
			return state, { tell { server = { remove = msg.forget } } }
		elseif msg.typed then
			if msg.fresh then
				state.address, state.key, state.added = "", "", nil
			end
			if msg.typed == "address" then
				state.address = msg.value
			else
				state.key = msg.value
			end
			return state
		elseif msg.add then
			if string.match(msg.add, "%S") == nil then
				return state
			end
			state.added = msg.add
			return state, { tell { server = { add = msg.add, key_env = if msg.key ~= "" then msg.key else nil } } }
		elseif msg.menu then
			state.menu = msg.menu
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
				description = about(find(voice.engines, voice.listen), "Your voice stays on this computer.", "Your voice goes to this service, with your key."),
				pick(state, "listen", voice.engines, voice.listen),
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
				description = "What answers are written and read in. What you say is heard in any the recognizer knows.",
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
			models_row(voice, state),
			ui.text { "A service needs its key in Settings, Environment: GROQ_API_KEY, OPENAI_API_KEY, DEEPGRAM_API_KEY, ELEVENLABS_API_KEY, MISTRAL_API_KEY, GOOGLE_API_KEY, GEMINI_API_KEY or OPENROUTER_API_KEY.", size = "small", tone = "muted", wrap = true },
		}
	end,
}
