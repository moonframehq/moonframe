-- The mic beside Send in a chat's message box, with the Voice plugin on: a tap
-- and the user talks with the agent. Hold and release to send one text instead.
-- What they say is sent as a message, and
-- the answer is read to them. While it is on, the mic is lit in a color that
-- shows who talks, and a tap ends it, sending what was being said. The first tap asks what hears and reads:
-- open models on this computer, once downloaded, or the Mac's own; Settings has
-- the services.
--
-- The `voice` provider listens and reads (examples/plugins/voice). No plugin
-- may send in a chat, so this button is the shell's own.

local speech_models = use "speech-models"
local voice_answers = use "voice-answers"

type Props = {
	id: string,
	chat: string?,
	window: number?,
	voice: any?,
	mac: boolean?,
	open: boolean?,
}

type State = {
	open: boolean,
	-- A start was asked for, and not answered yet.
	pending: boolean,
	pressing: boolean?,
	-- Counts the conversations, so each hears only its own answers.
	talks: number,
	problem: string?,
}

local PROVIDER = "provider:voice"
-- What the app's window grows to, at least, for the panel to fit.
local ROOM = { width = 680, height = 600 }

-- Said alone, they end the answer rather than go to the agent.
local STOPS = { ["stop"] = true, ["stop it"] = true, ["be quiet"] = true, ["quiet"] = true, ["never mind"] = true, ["nevermind"] = true, ["cancel"] = true }

local LOOKS: { [string]: { look: string, tip: string } } = {
	starting = { look = "starting", tip = "Getting ready…" },
	listening = { look = "listening", tip = "Listening. Click to end" },
	hearing = { look = "hearing", tip = "Hearing you. Click to send it and end" },
	transcribing = { look = "working", tip = "Writing down what you said" },
	speaking = { look = "speaking", tip = "Answering. Click to stop this answer" },
	muted = { look = "muted", tip = "Muted. Click to end" },
}

-- The microphone gives nothing, not even a room's noise.
local SILENT = { look = "muted", tip = "No sound from the microphone: allow it in your system's privacy settings. Click to end" }
local FINISHING = { look = "working", tip = "Writing down what you said. Click to drop it" }

local function tell(msg: any): any
	return { to = PROVIDER, msg = msg }
end

-- Whether the conversation held aloud is this button's: another of the app's
-- windows has one of the same name.
local function mine(voice: any, id: string, window: number?): boolean
	local owner = voice and voice.state ~= "off" and voice.owner
	local tail = `voice-mode#{id}`
	return type(owner) == "string" and string.sub(owner, -#tail) == tail and (voice.window == nil or voice.window == window)
end

local function opened(state: State): { any }
	state.open = true
	return { { to = "app:grow", msg = ROOM }, { to = "shell", msg = "tools-open" } }
end

local function closed(state: State): any
	state.open = false
	return { to = "shell", msg = "tools-closed" }
end

local function begin(state: State, hold: boolean?): any
	state.pending, state.problem = true, nil
	state.talks += 1
	return tell { start = true, hold = hold }
end

local function plain(text: string): string
	return (string.gsub(string.gsub(string.lower(text), "[%p]", ""), "^%s*(.-)%s*$", "%1"))
end

local function note(text: string): any
	return ui.text { text, size = "small", tone = "muted", wrap = true }
end

local function choice(icon: any, title: string, about: string, ...: any): any
	return ui.column {
		class = "voice-choice",
		gap = "small",
		ui.row { gap = "small", align = "center", ui.icon { name = icon, size = "small" }, ui.text { title, weight = "semibold" } },
		note(about),
		...,
	}
end

-- The first of `list` that `fits`, `name` before the others.
local function first(list: { any }?, name: string?, fits: (any) -> boolean): any
	local found = nil
	for _, item in list or {} do
		if fits(item) and (found == nil or item.name == name) then
			found = item
		end
	end
	return found
end

local function ready(...: any): boolean
	for _, item in { ... } do
		if item.model.state ~= "ready" then
			return false
		end
	end
	return true
end

-- What a user who has picked nothing yet, or whose pick is not ready, sees.
local function panel(voice: any, state: State, mac: boolean): any
	local runs_here = function(item: any): boolean
		return item.model ~= nil
	end
	local reader = first(voice.voices, voice.speak, runs_here)
	-- One that finds the language itself, for a whole conversation, and one
	-- that is told, small enough to have for dictation alone.
	local hearer = first(voice.engines, voice.listen, function(item)
		return item.model ~= nil and item.languages == nil
	end)
	local light = first(voice.engines, voice.listen, function(item)
		return item.model ~= nil and item.languages ~= nil
	end)
	hearer = hearer or light
	local language = light and first(light.languages, nil, function(item)
		return item.id == light.language
	end)
	return ui.column {
		class = "voice-panel",
		gap = "normal",
		ui.text { "Talk with this chat", weight = "semibold" },
		state.problem and ui.text { state.problem, size = "small", tone = "danger", wrap = true },
		hearer and reader and choice(
			"cpu",
			"On this computer",
			"Free, with no key or account. Your voice stays here, and only its words go to the chat.",
			if ready(hearer, reader)
				then ui.row { ui.button { "Start Talking", icon = "mic", variant = "primary", small = true, msg = { take = { listen = hearer.name, speak = reader.name }, start = true } }, ui.spacer() }
				else speech_models { id = "both", compact = true, together = true, engines = { hearer }, voices = { reader }, listen = hearer.name, speak = reader.name, asked = { take = { listen = hearer.name, speak = reader.name }, stay = true }, to = PROVIDER }
		),
		light and choice(
			"mic",
			"Dictation only",
			`Hold the mic, speak and release to send text. Hears {if language then language.name else "one language"}; pick another in Voices and services.`,
			if ready(light)
				then ui.row { ui.button { "Use It", variant = "outline", small = true, msg = { take = { listen = light.name, speak = voice.speak } } }, ui.spacer() }
				else speech_models { id = "light", compact = true, engines = { light }, listen = light.name, asked = { take = { listen = light.name, speak = voice.speak }, stay = true }, to = PROVIDER }
		),
		mac and choice(
			"laptop",
			"The Mac's own",
			"Nothing to download. Its voice is plainer, and Dictation must be on in System Settings, Keyboard.",
			ui.row { ui.button { "Start with It", icon = "mic", variant = "outline", small = true, msg = { take = { listen = "apple", speak = "system" }, start = true } }, ui.spacer() }
		),
		ui.divider(),
		ui.row { ui.button { "Voices and services…", icon = "settings", small = true, variant = "ghost", msg = "manage" }, ui.spacer() },
	}
end

-- Keep the pointer on the same row through startup and every redraw.
-- The release belongs to the original press even outside the button.
local function mic(voice: any, active: boolean, pending: boolean): any
	local now = LOOKS[voice.state] or LOOKS.listening
	if not active then
		now = { look = "idle", tip = "Hold to speak and release to send text. Click for hands-free voice" }
	elseif voice.finishing then
		now = FINISHING
	elseif voice.silent and voice.state == "listening" then
		now = SILENT
	elseif voice.held then
		now = { look = "hearing", tip = "Release to send text" }
	end
	local look = now.look
	-- The light behind the mic swells with whoever talks.
	local side = if not active then 26 else 20 + math.floor(6 * math.clamp(voice.level or 0, 0, 1))
	local action = if pending then nil elseif not active then "mic" elseif voice.finishing then "end" elseif voice.state == "speaking" then "hush" else "finish"
	-- VoiceOver activates the named button directly. Its full-size child
	-- takes mouse-down and stops it before the button can arm a click.
	return ui.row {
		msg = action,
		tooltip = now.tip,
		shrink = false,
		ui.row {
			width = 26,
			height = 26,
			shrink = false,
			align = "center",
			justify = "center",
			cursor = "pointer",
			pointer = { press = action or "wait", cancel_on_loss = true },
			ui.row {
				class = if active then "voice-mic" else "voice-idle",
				state = look,
				width = side,
				height = side,
				shrink = false,
				align = "center",
				justify = "center",
				ui.icon { class = if active then "voice-mic-icon" else nil, state = look, name = if look == "muted" then "mic-off" else "mic", size = "small" },
			},
		},
	}
end

return component {
	title = "Voice Mode",
	category = "Simple",
	icon = "mic",
	description = "The mic beside Send: talk with the chat and hear its agent answer, lit in a color that shows who talks, and what to set up the first time.",
	when = "Simple's chats only: the `voice` provider listens for its `talkers`.",
	props = {
		["id"] = "one per chat drawn",
		["chat"] = "the `app.chat` chat, once started",
		["window"] = "the `app.window.id` it is in",
		["mac"] = "the Mac's own recognizer and voice are there to pick",
		["voice"] = "stands in for `app.voice`, for a preview",
		["open"] = "the setup panel is open, for a preview",
	},
	styles = {
		[".voice-mic"] = { radius = 13, transition = "fast ease-out" },
		[".voice-idle"] = { radius = 6, color = "muted-foreground" },
		[".voice-idle:hover"] = { background = "list-hover" },
		[".voice-mic:listening"] = { background = "accent/18" },
		[".voice-mic:starting"] = { background = "muted-foreground/15" },
		[".voice-mic:hearing"] = { background = "danger" },
		[".voice-mic:working"] = { background = "warning/22" },
		[".voice-mic:speaking"] = { background = "#8b5cf640" },
		[".voice-mic:muted"] = { background = "muted-foreground/15" },
		[".voice-mic-icon:listening"] = { color = "accent" },
		[".voice-mic-icon:starting"] = { color = "muted-foreground" },
		[".voice-mic-icon:hearing"] = { color = "#ffffff" },
		[".voice-mic-icon:working"] = { color = "warning" },
		[".voice-mic-icon:speaking"] = { color = "#8b5cf6" },
		[".voice-mic-icon:muted"] = { color = "muted-foreground" },
		[".voice-panel"] = { padding = 2 },
		[".voice-choice"] = { background = "secondary/60", radius = 8, padding = 10 },
	},
	example = {
		id = "example",
		voice = { state = "hearing", owner = "voice-mode#example", level = 0.5, chosen = true },
	},

	init = function(previous: State?, _props: any, restored: boolean): State
		if previous and not restored then
			return previous
		end
		return { open = false, pending = false, talks = 0, problem = nil }
	end,

	-- Another chat shows: the microphone never stays on for one out of sight.
	leave = function(_state: State, _props: any): { any }
		return { tell { stop = true } }
	end,

	update = function(state: State, msg: any, _props: Props): (State?, { any }?)
		if type(msg) == "table" and msg.press then
			if msg.button ~= "left" then
				return nil, nil
			elseif msg.phase == "up" then
				if not state.pressing then
					return nil, nil
				end
				state.pressing = false
				return state, { tell(if msg.cancelled then { stop = true } else { release = true }) }
			elseif msg.phase ~= "down" or msg.press == "wait" then
				return nil, nil
			elseif msg.press == "mic" then
				state.pressing = true
				return state, { begin(state, true) }
			end
			msg = msg.press
		end
		if msg == "mic" then
			return state, { begin(state) }
		elseif msg == "setup" then
			state.problem = nil
			return state, opened(state)
		elseif msg == "close" then
			return state, { closed(state) }
		elseif msg == "manage" then
			return state, { closed(state), { to = "app:window", msg = { open = "voice-settings" } } }
		elseif msg == "finish" then
			return state, { tell { finish = true } }
		elseif msg == "end" then
			return state, { tell { stop = true } }
		elseif msg == "hush" then
			return state, { tell { hush = true } }
		elseif type(msg) ~= "table" then
			return nil, nil
		elseif msg.take then
			-- What a panel's choice hears and reads with; its download goes on
			-- with the panel open.
			local sends = { tell { use = msg.take } }
			if msg.start then
				table.insert(sends, begin(state))
			elseif not msg.stay then
				table.insert(sends, closed(state))
			end
			return state, sends
		elseif msg.say then
			return state, { tell { say = msg.say, text = msg.text, done = msg.done } }
		elseif msg.reply ~= "voice" then
			return nil, nil
		elseif msg.action == "start" then
			state.pending = false
			if not msg.ok then
				state.pressing = false
				state.problem = msg.error or "The voice could not start."
				return state, if state.open then {} else opened(state)
			end
			return state, if state.open then { closed(state) } else {}
		elseif msg.ended then
			state.pressing = false
			if not msg.error then
				return state, nil
			end
			state.problem = msg.error
			return state, opened(state)
		elseif type(msg.said) == "string" then
			if not msg.held and STOPS[plain(msg.said)] then
				return state, { tell { hush = true }, { to = "parent", msg = "stop" } }
			end
			return state, { { to = "parent", msg = { spoken = msg.said } } }
		end
		return state, nil
	end,

	build = function(props: Props, state: State, app: any): any
		local voice = props.voice or (app and app.voice)
		-- The plugin is off, or the build has no `voice`.
		if not voice then
			return ui.row { float = "top-left", width = 0, shrink = false }
		end
		local open = state.open or props.open == true
		local active = mine(voice, props.id, props.window)
		if active or (voice.chosen and not open) then
			return ui.row {
				align = "center",
				shrink = false,
				mic(voice, active, state.pending),
				active and not voice.held and voice_answers { id = `answers-{props.id}-{state.talks}`, chat = props.chat },
			}
		end
		return ui.popover {
			open = open,
			dismiss = "close",
			side = "top",
			align = "end",
			gap = 6,
			width = 360,
			keys = { escape = "close" },
			content = if open then panel(voice, state, props.mac == true) else ui.column {},
			ui.button {
				icon = "mic",
				small = true,
				variant = "ghost",
				tooltip = "Talk with this chat",
				disabled = state.pending,
				msg = if open then "close" else "setup",
			},
		}
	end,
}
