-- The mic, the message box hint and the instruction for a spoken reply.
local voice_mode = use "voice-mode"

-- What the agent of a chat talked with aloud is told.
local ALOUD = [==[The user is talking with you by voice. What they say is written down by a speech recognizer, so read past a misheard word, and what you write is read to them as you write it. Answer as you would speak: a few short sentences in {language}, in plain words, with no Markdown, list, code, link or emoji. What is better seen than heard (code, figures, a table, a plan) goes in the window; say in a sentence that it is there. Before work that takes more than a moment, say first, in one sentence, what you are going to do.]==]

-- The message box's grey text meanwhile.
local HEARD: { [string]: string } = {
	starting = "Getting ready…",
	listening = "Listening. Talk, or type",
	hearing = "Listening…",
	transcribing = "Writing down what you said…",
	speaking = "Answering. Click the mic to stop",
	muted = "Muted. Type, or click the mic to end",
}

local function heard(voice: any): string
	if voice.state == "listening" and voice.silent then
		return "No sound from the microphone. Is it allowed?"
	elseif voice.held and not voice.finishing then
		return "Listening… Release to send text"
	elseif voice.state == "listening" and voice.missed then
		return "No words in that. Say it again, or type"
	end
	return HEARD[voice.state] or HEARD.listening
end

-- The note above while `id`'s mic button (voice-mode) in `window` is on.
local function aloud(voice: any, id: string, window: number?): string?
	local owner = voice and voice.state ~= "off" and voice.owner
	local tail = `voice-mode#{id}`
	if type(owner) ~= "string" or string.sub(owner, -#tail) ~= tail or (voice.window ~= nil and voice.window ~= window) then
		return nil
	end
	local language = "English"
	for _, known in voice.languages or {} do
		language = if known.id == voice.language then known.name else language
	end
	return (string.gsub(ALOUD, "{language}", language))
end

return component {
	title = "Voice Chat",
	category = "Simple",
	icon = "mic",
	description = "The controls and agent instructions for a spoken conversation.",
	when = "Simple’s chat only.",
	props = {
		["id"] = "the mic for this chat",
		["chat"] = "the chat ID, absent for a new chat",
		["voice"] = "the voice provider’s current state",
		["window"] = "the window containing the mic",
	},
	example = {},

	build = function(props: any): any
		if not props.voice then
			return ui.text { "Voice chat", tone = "muted" }
		end
		local window = props.window or {}
		local note = aloud(props.voice, props.id, window.id)
		return {
			mic = voice_mode { id = props.id, chat = props.chat, window = window.id, mac = window.platform == "macos" },
			note = if props.voice.held then nil else note,
			placeholder = note and heard(props.voice),
		}
	end,
}
