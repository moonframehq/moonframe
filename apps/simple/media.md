# Media library in a generated Simple window

Mount `media-library` directly from the window's view and give it the available
space. Keep the same component id across edits. This is a complete window for
a personal collection built with **Add files**.

```luau
local library = use "media-library"

return mod {
    view = function()
        return library { id = "home", title = "My collection" }
    end,
}
```

The system picker accepts multiple local music and video files. Picking adds
them without starting playback or scanning nearby files. The browser uses
filenames, including these conventions when present.

- `Artist - Song.flac`
- `Artist - Album - 02 - Song.m4a`
- `Series - S02E04 - Episode.mkv`

Open an album, artist or season to queue its local entries in order. Click a
title for details, **Play next** to move it to the front or the heart to keep
it in Favorites. The queue holds a title once. Move entries with the arrows.
Playback advances at the end of a title. **Browse** keeps a small picture
visible while navigating. Click the subtitle control to cycle tracks and Off.

## Supply a catalogue

Pass a new `items` list when the source changes. Each row needs a stable,
unique, non-secret `id` of 1–96 ASCII letters, digits, dots, underscores or
hyphens. Use `kind = "track"`, `"film"` or `"episode"`. A local path can
supply a missing title and distinguish audio from video. Track, season,
episode and year are numbers. Duration and cue times are in seconds.
Subtitle cues are ordered and non-overlapping within each track.

```luau
local library = use "media-library"

local items = {
    {
        id = "session-2", kind = "track", title = "Rehearsal",
        artist = "Quartet", album = "Studio sessions", track = 2,
        path = "/Users/me/Music/rehearsal.flac", duration = 182,
        artwork = "/Users/me/Music/cover.jpg",
    },
    {
        id = "film-1", kind = "film", title = "The crossing",
        year = 2025, genre = "Documentary", description = "A winter voyage.",
        source = "Festival catalogue", remote = true,
    },
    {
        id = "field-1-2", kind = "episode", title = "Delta",
        show = "Field notes", season = 1, episode = 2,
        path = "/Users/me/Movies/delta.mp4",
        subtitles = {
            { label = "English", cues = {
                { from = 1.5, to = 4, text = "At the river mouth." },
            } },
        },
    },
}

return mod {
    view = function()
        return library { id = "home", title = "Collection", items = items }
    end,
}
```

Use real absolute paths only for files the user intends to open. A path grants
no access. Simple's [media provider](../../docs/media.md) checks each request,
including resume and the next item. Only direct instances in `window-<number>`
and `saved-<number>` can ask. The provider accepts its usual app files,
Movies/Simple exports and files granted to this window or the chat. For any
other file, use **Choose file…** in the player, then press Play. Artwork uses
the usual `ui.image` permissions for local images and the image cache.

For remote metadata, have the caller supply display fields only. Set
`remote = true` to ignore a row's playback path. Omit credentials, signed
URLs, tokens and headers from the window and props. The library makes no
network requests. A metadata-only entry can be paired with a local copy
through the picker for this session.

Simple saves the paths explicitly imported with **Add files**, favorites,
queue and resume points in this component's local state. Removing an import
leaves the file on disk. Catalogue paths and local pairings for supplied
entries stay out of this state. Grants can expire between runs. Reopening
never starts playback.

Playback requires a Simple build with the native media player and video
surface (macOS, FFmpeg 7). One player is shared with the clip editor.
Visible playback reports progress about once a second. The engine pauses
unwatched playback. It uses the system audio output. Change devices in
system settings. The library supports supplied timed text only. There is
no embedded subtitle extraction or audio tag scan.
