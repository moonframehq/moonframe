# Voice

Talk with a chat in [Simple](../../../apps/simple), and hear its agent answer.
Turn it on in **Settings… → Plugins**: each message box gets a mic beside Send.

- **Hold the mic to speak, then release to send one text message.** Pause as
  often as you like. The answer stays in text and your typed draft stays put.
  Dictation works even if the selected speaking voice is unavailable. Losing
  the press, for example by switching windows, discards the recording.
- **Click for hands-free conversation.** A pause ends what you say, which is sent as a message,
  and the answer is read to you sentence by sentence while it is still written.
  The mic lights up meanwhile: blue as it listens, red as it hears you, amber as
  it writes down what you said, violet as it answers.
- Click the mic again to end: what you were saying is still written down and
  sent. While it answers, a click stops that answer. "Stop" or
  "never mind", said alone, stops the agent too. You can type all the while.
- If the mic is crossed out, it gives no sound at all: allow Simple under
  **System Settings → Privacy & Security → Microphone**, or pick another input.
- The microphone is off while an answer is read, as it would hear itself. With
  headphones, turn on **Talk over an answer** in Voice's gear in **Settings… → Plugins**.
- It is on for the chat you see only: show another and it ends.

## No key, no service

The first click offers ways that need no account, and keep the sound of your
voice on your computer. Each model is downloaded once from Hugging Face, and
deleted, on its own:

| | Hears | Reads | To download |
| --- | --- | --- | --- |
| On this computer | [Parakeet TDT 0.6B v3](https://huggingface.co/nvidia/parakeet-tdt-0.6b-v3) (NVIDIA, CC BY 4.0), 25 European languages | [Supertonic 3](https://huggingface.co/Supertone/supertonic-3) (Supertone, OpenRAIL-M), 10 voices, 31 languages | 740 MB and 400 MB |
| Dictation only | [TinyASR](https://huggingface.co/TelegramMessenger/TinyASR) (Telegram, Apache 2.0), over 70 languages, one at a time | | About 35 MB for each group of languages |
| The Mac's own | Apple's on-device recognizer | `say` | Nothing to download |

Parakeet makes fewer mistakes and finds the language by itself; it takes about
800 MB of memory. TinyASR takes about 120 MB and has to be told the language:
pick it under **You speak** in Voice's gear. It hears a whole conversation too,
with any voice to read the answers.

The models run on the processor, Parakeet and Supertonic in [Mario Zechner's
speech engine](https://github.com/badlogic/pi-roam-voice) (MIT), and leave the
memory ten minutes after the last talk. Supertonic's licence has rules on use, such as
not imitating someone who did not agree to it.

What you said still goes to the chat's agent, as any message does.

## Services and programs

Voice's gear in **Settings… → Plugins** also lists speech services, with your own key from
**Settings… → Environment**: to hear, OpenAI, Groq, Deepgram, ElevenLabs, Mistral
and Google; to read, ElevenLabs, OpenAI, Gemini, Google Cloud, Deepgram and
OpenRouter. Your voice, or the answers, then go to that service.

These programs run on your computer, once you install them:

| | To | Needs |
| --- | --- | --- |
| [sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx) | hear | `sherpa-onnx-offline`, and a model unpacked in `~/.local/share/sherpa-onnx` |
| [whisper.cpp](https://github.com/ggml-org/whisper.cpp) | hear | `whisper-cli`, and `~/.local/share/whisper/ggml-base.bin` |
| [Piper](https://github.com/OHF-Voice/piper1-gpl) | read | `piper`, and voices (`.onnx` with `.onnx.json`) in `~/.local/share/piper` |

To add another, or to offer fewer, see
[`providers/voice/provider.toml`](providers/voice/provider.toml): the settings
list the engines it names, and no others.

## Your own servers

Under **Your own servers**, **Find on This Computer** adds the speech servers
already running, on ports 8000, 8080, 8880 and 5002. Or type an address: `https`,
or one on this computer. If it wants a key, put it in **Settings… → Environment**
under a name that begins with `VOICE_`, and give that name. No other key is ever
sent to a server you add.

Voice asks the server which models and voices it has, and adds those that hear or
read to the two lists. It works with:

- any server with OpenAI's speech requests: [vLLM](https://docs.vllm.ai) running
  Voxtral, Speaches (Whisper), LocalAI, Kokoro-FastAPI;
- `whisper-server` of whisper.cpp, started with
  `--inference-path /v1/audio/transcriptions`;
- a [Coqui](https://github.com/idiap/coqui-ai-TTS) `tts-server`.

Add a server again to have it looked at again, as after it got a new model.

The plugin provides the Settings page in `mods/voice-settings` and the native
provider in `providers/voice` (`crates/moonframe-speech`, the `voice` feature).
Simple requires the `voice-chat` components directly because the mic sends
messages as the shell. It mounts them only while Voice is on and the
provider is available.
