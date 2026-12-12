# Matinee

Films and shows from Jellyfin and local files.
- Your Jellyfin libraries: Continue Watching, Next Up, the latest of each
  library, shelves, and a title's page with its seasons and episodes.
- The player for those and for local files, with sound and subtitle
  tracks. It opens again where you left off.

```sh
brew install ffmpeg@7 libass pkg-config   # the engine links FFmpeg and libass
moonframe app link examples/matinee
moonframe --profile matinee
```

The first launch builds the engine (`engine/`, a Rust crate of its own) into
`~/.cache/moonframe/matinee-engine`. That takes about a minute.

The launcher looks for Homebrew FFmpeg 7, 6 or 5 when the default is too
new for the engine's FFmpeg 7 bindings. For direct Cargo builds set
`PKG_CONFIG_PATH` to that installation's `lib/pkgconfig` directory.

## Playback

- Open multiple files with ⌘O to queue them. At the end of a video you
  have five seconds to cancel autoplay or start the next item immediately.
  Jellyfin episodes follow the server's episode order across seasons.
  Skip buttons appear when the server supplies media segments.
- Drop videos or subtitle files on the picture. Swipe horizontally to
  skip ten seconds. Move the pointer to reveal the transport. It fades
  while playing.
  Space plays or pauses outside text fields. ⌘← and ⌘→ navigate chapters.
  ⌃⌘P toggles a separate always-on-top player.
- Hover over the timeline or drag to preview a frame and its timestamp.
  Release to seek once. A second FFmpeg reader opens on first use and
  keeps up to 32 previews in a private cache. Remote previews use the
  same authenticated stream and need a seekable connection.
- macOS Now Playing and media keys control playback even in the floating
  player. Skip ten seconds, seek, or go to the next queued video. With
  chapters, Previous goes back a chapter and Next advances a chapter
  when the queue is empty. Preloading a title leaves Now Playing alone.
- Open Playback Settings with ⇧⌘T for chapters, audio and subtitles,
  playback speed (0.5× to 3× with pitch correction), text size and timing.
  Speed, autoplay, size and preferred track languages persist. Audio and
  subtitle offsets reset for each file. Language choices apply on next open.
- Put `Film.srt` or `Film.eng.ass` beside `Film.mkv` or add a subtitle
  file with ⇧⌘U. SRT, ASS, SSA and WebVTT files up to 16 MB are supported.
  An exact stem match is selected when there is no preferred or default
  embedded subtitle and subtitles are enabled.
- Standard six- and eight-channel output devices receive surround PCM.
  The speaker layout depends on your CoreAudio device.

## Styles

The **View** menu picks how Home and the libraries look. The shell keeps
the choice, ticks it in the menu, and hands it to the home mod. Each style
is a component of its own:

| Home | Shortcut | Component |
| --- | --- | --- |
| Marquee (default): one title fills the top, rows rise out of its fade | ⌘1 | `marquee-home` |
| Tonight: one big Resume, the queue after it, what is new | ⌘2 | `tonight-home` |
| Index: groups down the left, the title whole on the right; ↑↓ ↩ | ⌘3 | `index-browser` |
| Week: a column per day of what was watched, added and airs | ⌘4 | `week-board` |
| Projection: one picture in focus on black; ←→ ↑↓ ↩ | ⌘5 | `projection-view` |

| Films and Shows | Shortcut | |
| --- | --- | --- |
| Wall (default): every title, with a search, chips, sort and a letter rail | ⌥⌘1 | `poster-wall` |
| Index | ⌥⌘2 | `index-browser` |
| Projection | ⌥⌘3 | `projection-view` |

The **Go** menu has Home (⌘0), Films (⇧⌘F), Shows (⇧⌘S), Back (⌘[),
Open File (⌘O), Refresh (⌘R) and Sign Out. A library can hold more titles
than a provider may publish at once (10,000 values), so the library
narrows and sorts the Wall itself and sends one page.

## The library

`providers/library` (Python, standard library only) signs in to Jellyfin
with a password or **Quick Connect**, or finds servers on the network
(UDP 7359). It keeps:

- each server (no secrets) in `~/.local/state/moonframe/matinee/servers.json`;
- its token in the macOS keychain (`moonframe-matinee`);
- the artwork it downloads in `~/.cache/moonframe/images/matinee`, the one
  cache folder `ui.image` may read.

Each playable item carries `play = { server, item, start }`. The engine
then streams it straight from the server (direct play: it decodes
everything), with the token taken from the keychain, so no token is ever
published. It reports start, progress every ten seconds, pause and stop,
so resume points and watched marks match every other Jellyfin client.

Process providers only publish, so a click is what hands an item to the
engine: the home mod sends `{ play = item.play }`, and the shell turns to
the player.

### A far server

Each request to a server 180 ms away costs a round trip or two, and a seek
in a big MKV takes several requests, each starting slow. So:

- **Opening a title's page prepares it:** the engine opens the stream and
  seeks to the resume point, paused and unreported, while the page shows.
  For a show, it asks Jellyfin which episode is next. Play then starts in
  well under a tenth of a second instead of about five.
- **Pages show at once:** the library fetches, three at a time, the
  pages of everything on the home rows and their shows. It keeps every
  page and shelf it fetched, shows that at once, and fetches it again.
- **The last home rows show at launch** (`home.json`), while they are
  fetched again.
- **Kept-alive connections, side by side:** each thread keeps its
  connection, the home rows are fetched in parallel, and artwork six at a
  time.
- **The engine reads little before playing:** 512 KB to know the streams,
  and one kept connection for the seeks.

## How it plays

- **The engine is a process** (`providers/engine`). FFmpeg reads the
  container (MKV, MP4, TS, ...) and VideoToolbox decodes the video.
  Whatever the hardware can't decode, FFmpeg decodes in software. A crash
  never takes the window down: the app starts the engine again.
- **Frames go to `ui.video`'s ring** (`matinee`) as NV12 or P010, copied
  once from the decoder's planes. The window's shader turns them into
  colour with the frame's matrix and range. HDR10 and HLG show with
  `color = "rec2100-pq"` / `"rec2100-hlg"` and `extended`.
- **Subtitles are drawn into the frame** by the engine. Text formats (SRT, WebVTT, ASS with its styles and
  the file's fonts) go through libass. Picture formats (PGS, VobSub, DVB)
  are blended as they are. Over HDR video, white is a paper white
  (203 cd/m²), not the brightest the screen can do.
- **Where each file was left** is kept in
  `~/.local/state/moonframe/matinee/places.json`. Opening the file again
  resumes there and offers **Start over**.
- **The sound is the clock.** Video waits for it. A frame later than 80 ms
  is dropped and counted.

| Do this | To see |
| --- | --- |
| **Open…** (⌘O) a 4K HEVC 10-bit MKV | `HEVC 3840×2160 p010 HDR · VideoToolbox`, 24 i/s shown, 0 dropped |
| Click the picture | Play and pause |
| **Audio & Subtitles** (⇧⌘T) | A panel beside the picture; switching plays on from the same place |
| ↑ / ↓, ⇧⌘M, ⌃⌘F | Volume, mute, full screen (`app:command` `toggle-fullscreen`) |
| ← / → (⇧ for a minute) | Skip 10 s, with the new frame shown at once even when paused |
| Drag the scrubber | Preview the target without interrupting playback, then seek on release |

## Testing without the app

```sh
export PKG_CONFIG_PATH="$(brew --prefix ffmpeg@7)/lib/pkgconfig"
cargo build --release --manifest-path examples/matinee/engine/Cargo.toml --target-dir target/matinee
uv run --no-project examples/matinee/engine/test_playback.py target/matinee/release
target/matinee/release/matinee-engine FILE --for 10 --volume 0   # prints its state each second
target/matinee/release/grab /tmp/frame.ppm                          # the newest frame, while it plays
```

`MATINEE_OPEN=FILE` (with `MATINEE_START` and `MATINEE_VOLUME`) makes the
engine open a file as it starts, `MATINEE_PLAY='{"server":..,"item":..}'`
play a server's item, and `MATINEE_DETAIL=ITEM` the library open a title's
page, `MATINEE_SHELF=movies` a library and `MATINEE_WEEK=1` the week's
board. That is how a test drives the real window.

A Jellyfin to test against, in Docker (finish its setup through its API:
`/Startup/Configuration`, `/Startup/User`, `/Startup/Complete`, then
`/Library/VirtualFolders`):

```sh
docker run -d --name matinee-jellyfin -p 8096:8096 \
  -v /tmp/matinee-jf/config:/config -v /tmp/matinee-jf/cache:/cache \
  -v /tmp/matinee-jf/media:/media:ro jellyfin/jellyfin
```

Jellyfin marks a video under five minutes watched when it stops, instead
of keeping a resume point, so test resuming with a longer one.
A window capture (`MOONFRAME_CAPTURE`) can't see the native video layer, so
use `grab` to look at the picture.

## Measuring the player window

Build the engine as above and run the frame profiler on macOS. The benchmark
creates an isolated profile and a muted, generated 720p clip. It waits for real
playback, shows the controls for four seconds, then moves the scrubber 120
times over four seconds. The player, engine and native video surface are the
ones being measured. The driver replaces only the shell and supplies input.

```sh
cargo build --locked -p moonframe-app --no-default-features --features gpui,video,studio,exec,restart,profiler
uv run --no-project scripts/matinee-bench.py --binary target/debug/moonframe --engine target/matinee/release/matinee-engine
```

The JSON reports GPUI draw and main-thread work times in milliseconds,
including p50, p95, p99 and the count over 8.33 ms. The native video decoder
runs separately. Keep the window visible, or use `--foreground` in a VM.
For comparisons, run the same script back to back on one machine, passing
each build's `--binary`, `--engine` and `--app /path/to/examples/matinee`.
