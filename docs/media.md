# Media: preview and export an edit

The `media` provider plays an edit document (`crates/moonframe-edit`, the
format is in `plans/cutaway.md`) into a `ui.video` with its sound, and
exports it to an .mp4. It also learns what each file holds and makes its
thumbnails and waveform. An app writes no video code: it sends the document
and shows what `app.media` says. macOS first, behind the `media` feature
(the starter has it; a library app adds `features = ["media", "video"]`).

## How the parts fit

```text
mod ── { open = document } ──► media provider ── stdin ──► engine
app.media ◄── publish ─────────  (relay)  ◄──── stdout ───  (FFmpeg, VideoToolbox, CoreAudio)
ui.video { source = app.media.ring } ◄──────── frame ring ── engine
```

- The engine (`crates/moonframe-media/engine`) is a program of its own that
  links FFmpeg, so the app never does and a decoder that crashes never takes
  the window with it. It reads files with FFmpeg, decodes with VideoToolbox
  for heavy streams (HEVC, ProRes, past HD) and FFmpeg's own decoder on
  every core for the rest (quicker to scrub), plays sound through CoreAudio,
  and encodes with VideoToolbox.
- The `media` provider starts it and relays. In a checkout of Moonframe it
  builds the engine from source the first time (`app.media.state` is
  `"building"` meanwhile; it needs `brew install ffmpeg@7 pkg-config`: the
  bindings don't build with FFmpeg 8 or later, and a Homebrew 7, 6 or 5 is
  found beside it). A
  bundle carries it with `PAYLOAD=DIR just bundle-app`, or it is found beside
  the app, on the `PATH`, or at `MOONFRAME_MEDIA_ENGINE`.
- On a Mac without the FFmpeg it needs, `app.media.state` is `"missing"` and
  `install` is `{ command, homebrew }`: a command for the user to run, which
  installs Homebrew first when `homebrew` is true. Nothing is tried until
  `"again"`. `clip-editor` offers it with `run-command`, a terminal in which it
  is typed and waits for Return. The app never runs it, and types no command
  but the ones its own providers offer (`moonframe_providers::offers`).
- Only the mods named in `askers` may send it anything: it reads the files
  they name and writes the movies they export. Any other mod is refused
  with `{ media = { error = ... } }`.
- `components` lists components instead (`window-*/clip-editor`,
  `window-*/page/clip-editor` for one that another draws, or `**/clip-editor`
  for any installed app or plugin mod drawing the built-in component at any
  depth — never confined `received:*`, `scratch:*`, or `acme:*` entries). They
  may only play a clip or a small cut, look at it and save it: `clip`, `cut`,
  `play`, `pause`, `toggle`, `seek`, `scrub`, `step`, `rate`, `loop`, `volume`,
  `watching`, `probe`, `peaks`, `still`, `save`, `show`, `again` and `close`.
  They never say where a movie goes: `save` writes a new file in `folder` (a
  setting) of the user's Movies, and replaces nothing. Simple lists its editor
  as `**/clip-editor`.
- What they name may have been written by an agent, so they open only the
  app's own files, the movies saved in that `folder`, and what the user gave
  (picked, dropped or pasted, this run: `moonframe_providers::given`) to the
  window they are in, or to a component in `givers` (the chat's box).
  Any other file, there or not, is answered `{ media = { ask = PATHS } }`, and
  `clip-editor` asks the user to pick it in the system's panel. The engine
  opens the very file that was checked, even if a link leads elsewhere since,
  and refuses it once a link is in its place.
- They save only what they opened themselves: `save` while another's video is
  open is answered with an error.
- A `clip` or `cut` that cannot be opened leaves nothing open.
- With `wait = true` the engine starts at the first message, not with the app:
  `app.media.state` is `"waiting"` until then.
- The engine reads only local files, by absolute path, through FFmpeg's
  `file` protocol and the demuxers of single-file containers: no addresses,
  and no playlist (HLS, concat lists) reaches past the file.
- If the engine stops it starts again, waiting longer after each quick
  failure, and is handed the last document opened (none after `close`).
  Other messages sent while it is down are dropped, as for any link.

An app declares the provider:

```toml
# providers/media/provider.toml
kind    = "native"
# While playing, the playhead moves 20 times a second: only the newest matters.
publish = "latest"

[settings]
# The mods that may open files, probe them and export.
askers = ["editor"]
```

and shows the preview:

```lua
ui.video { source = app.media and app.media.ring or "", color = "rec709" }
```

## Messages

| Message | What it does |
| --- | --- |
| `{ open = document }` | Plays this document from where the playhead is; send it again after each edit. Learns about its files. |
| `{ clip = { path, at, play } }` | One file, without a document of your own: from `at` seconds in (0), playing if `play`. `app.media.clip` is its path. It pauses by itself unless its player says `"watching"` every few seconds, so one in a tab that closed stops. |
| `{ cut = { id, shots, titles, music, hidden, from, at, play } }` | A small edit for a player that keeps no document: `shots = { { path, from, to } }` follow each other with their sound, `titles = { { text, at, length } }` go over them and `music = { { path, volume, at, from, length } }` under them (volume 0.3, `at` in the cut, `from` in the file, to the end of either without `length`); `hidden = { video, titles, music }` leaves some out. `app.media.clip` is its `id`. Sent again it keeps its place, unless `at` is said, and plays or not as `play` says (`"toggle"` pauses it when it is the one playing); another cut starts at `from`. Pauses unwatched, as `clip` does. |
| `{ save = { name, id } }`, `{ save = false }`, `"show"` | For `components`: exports what is open to a new file named after `name`, cancels that, and shows the last one this component saved in the Finder. What went wrong comes as `{ media = { error } }`. |
| `{ still = { path, at, width } }` | Replies to the mod that asked, in the window that asked, with `{ still = { path, at, file, width, height, duration } }`, or its `error`: a PNG of the picture at `at`, 1280 wide unless asked, never wider than the file. |
| `"close"` | No document. |
| `"again"` | Looks for the engine, and the FFmpeg it needs, now: the user installed something. |
| `"play"`, `"pause"`, `"toggle"` | At the end, play starts again from 0 (or the loop's start). |
| `{ seek = t }`, `{ scrub = t }` | Moves the playhead; paused, the frame there is drawn. Of several waiting, only the last is done. |
| `{ step = n }` | Pauses and steps by `n` whole frames (`-1` or `1`), clamped to the document's frames. |
| `{ rate = r }` | Playback speed, clamped to `0.25`–`4.0` (`1` by default). Preserves audio pitch across `0.5`–`2.0` and mutes cleanly outside that range. Resets to `1` on `"close"` or switching clips. |
| `{ loop = { from = a, to = b } }`, `{ loop = false }` | Plays `a .. b` over and over. |
| `{ volume = 0.8 }` | 0 to 1. |
| `{ preview = 1920 }` | The preview's longer side in pixels (1280 by default). |
| `{ probe = path }` or `{ probe = { path, ... } }` | Learns about files not in the document, for an import. |
| `{ refresh = path }` | Learns about a file again: it changed. |
| `{ peaks = { path, rate, from, to } }` | Replies to the mod that asked, in the window that asked, with `{ peaks = { path, rate, from, values } }`: the waveform over `from .. to` seconds, at most `rate` a second (100), at most 8,000 values. |
| `{ export = { path, codec, width, height, bitrate } }` | Writes a movie: `path` is absolute, ends in `.mp4` or `.mov`, has no `..` and its folder is there; `codec` is `"h264"` (default) or `"hevc"`; the size, 16 to 7680 a side, the document's unless given. It is written in a private folder beside `path` and moved there whole; a file missing or damaged fails it. With `fresh` it never replaces a file, and `id` comes back in `app.media.export`. |
| `{ export = false }` | Cancels the export; nothing is left. |

## `app.media`

```lua
{
  ready = true,              -- false while the engine builds or failed
  state = "building",        -- only when not ready: "building", "waiting", "missing" or "failed"
  install = nil,             -- when "missing": { command = "brew install ffmpeg@7", homebrew = false }
  error = nil,               -- what went wrong, if something did
  ring = "mf-media-4242-1", color = "rec709",  -- a new name when the ring is replaced
  open = true,               -- a document is open
  clip = nil,                -- the file open with `clip`, or the `id` of the `cut`
  playing = false,
  playhead = 12.48,          -- seconds
  frame = 312,               -- integer frame index at playhead
  duration = 63.2, fps = 25, -- the document's
  rate = 1,                  -- playback speed (0.25 to 4.0)
  loop = { from = 2, to = 4 },
  volume = 1,
  preview = { width = 1280, height = 720, written = 312, skipped = 0 },
  files = {
    ["/Users/me/Movies/take3.mov"] = {
      pending = false,       -- true until thumbs and peaks are made
      duration = 102.4, fps = 25, width = 3840, height = 2160,
      video = true, audio = true,
      video_codec = "hevc", audio_codec = "aac", sample_rate = 48000, channels = 2,
      thumbs = { every = 2.0, width = 192, height = 108, count = 48, pattern = "/…/thumb-%02d.png" },
      peaks = { rate = 100, count = 10240, file = "/…/peaks.json" },
      error = nil,
    },
  },
  export = { path = "/…/cut.mp4", state = "running", progress = 0.42, seconds = 3.1, error = nil },
}
```

- `files` holds the open document's files and the 32 last probed, keyed
  by path, so it stays within a provider's bounds. Its `duration`, `fps`, `width`, `height`,
  `video` and `audio` are `moonframe_edit::Media`'s keys: copy them into
  `document.media[id]`.
- The thumbnail for `t` seconds into a file is
  `string.format(thumbs.pattern, math.min(math.floor(t / thumbs.every), thumbs.count - 1))`.
  They are PNGs in the app's image cache (`~/.cache/moonframe/images/media`,
  or `MOONFRAME_MEDIA_CACHE`), for `ui.image`; a `%` in the cache's
  path comes as `%%`, so the pattern formats as it is. Times before a
  file's picture starts show its first picture.
- Times are the file's own: in a QuickTime, MP4 or Matroska file a stream
  that starts late (sound 1 s in) keeps its delay; an MPEG stream counts
  from its first timestamp.
- `peaks.file` is JSON, `{ "rate": 100, "peaks": [0.12, ...] }`, each the
  loudest sample of its hundredth of a second, 0 to 1. Ask with `peaks` for
  values in Luau.
- `export.state` is `"running"`, `"done"`, `"failed"` or `"cancelled"`.

## What plays

- Video tracks composite bottom up: the last video track listed is at the
  bottom (V1 under V2). Each picture fits the frame whole, centred. Hidden
  tracks show nothing. A clip's `fade_in` and `fade_out` fade it.
- Audio tracks sound; muted ones don't. A clip's level is its track's
  `gain_db` plus its own `gain_db` plus its `gain` points (clip-relative
  seconds, in dB, a straight line between two), with its fades.
- Video tracks carry no sound: a take's sound is its linked clip on an audio
  track.
- Titles go over every picture, with their fades: white, on one line, low in
  the frame (macOS).
- Not yet: captions, `color`, `speed`, rotation metadata, proxies.

## Trying it

```sh
just media-engine                      # build it (needs FFmpeg)
just test-media                        # its tests, on files ffmpeg makes
crates/moonframe-media/engine/target/release/moonframe-media-engine probe FILE
crates/moonframe-media/engine/target/release/moonframe-media-engine export DOC.json OUT.mp4 [hevc]
crates/moonframe-media/engine/target/release/moonframe-media-engine play DOC.json
```

`MOONFRAME_MEDIA_SILENT=1` plays without the speakers (at their pace), and
`MOONFRAME_MEDIA_DECODE=hardware` or `software` picks the decoder.
`MOONFRAME_CAPTURE` can't see the preview (it is a native layer): read the
ring, as `crates/moonframe-media/engine/tests/engine.rs` does.
