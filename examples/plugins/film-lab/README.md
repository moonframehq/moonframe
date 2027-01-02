# Film Lab for Simple

In **Settings → Plugins**, enable **Film Lab** and choose the aperture in
the activity bar. Film Lab runs locally and starts its native worker on demand.

## Browse, import and organize

- **Open photo** edits one file. **Open folder** references originals in
  place, including subfolders. Hidden entries and symlinks are skipped.
  A page has up to 16 photos. Click a thumbnail to develop it. The Library
  button returns to the grid. Left and right move between photos. Press
  1–5 to rate, or 0 to clear. Save tags and an album in the inspector.
  Search file names, tags or albums and cycle the minimum star rating.
- **Import files** and **Copy card folder** make verified copies in the
  local library. On macOS, **Photos** and **Camera** offer system pickers.
  In the camera window, download the desired files and close to import
  completed downloads. **View imports** reopens local copies. A cancelled
  or interrupted import can leave previously verified originals in the roll.
- **Show places** opts into reading EXIF positions for the current page.
  On map-enabled builds, selecting a pin opens that photograph. The map
  provider may receive tile requests for the area shown. **Hide places**
  clears the coordinates. Coordinates are never stored in the catalogue.
- **Back up catalogue** creates a consistent SQLite snapshot in Moonframe's
  state directory under `photo/backup.sqlite`. It contains ratings, tags,
  locations, collections and edits. Back up the originals separately.
  To recover, quit all windows, preserve the current `photos.sqlite` and
  any associated `-wal` and `-shm` files elsewhere, then copy the snapshot
  to `photo/photos.sqlite`. Reopen your folders. The database grants no
  file access. Identical content at another path inherits its edits on open.

## Develop and export

Choose Portra 400 with Endura or Crystal paper, Velvia 100 slide film or
Tri-X 400 monochrome. Set exposure, contrast, grain, illuminant, push/pull,
diffusion, halation and crop in the inspector. The 40-bin histogram shows
the display preview. **Original** shows the input, **Compare** puts both
views side by side. **Loupe** develops a 420 × 320 region at the view
centre from the original. Pan to move the sample. On Mac the still video
surface adds a thirds grid and pixel readout when available.

Each completed adjustment saves a recipe. Undo/redo covers up to 100 states
in the current session. **Duplicate** creates a persistent variant. **Next**
cycles saved variants. **Reset** keeps the stock and resets other settings.
The file stays untouched. **Recipe review** accepts partial JSON from a person
or agent, for example `{"stock":"trix","grain":40,"exposure":0.5}`.
Preview it beside the current edit and explicitly apply or discard it.
No agent receives image data, paths or a direct write channel.

**Export PNG** renders from the original using the selected crop and colour
space. Choose a new filename. The output is tagged sRGB or Display P3.
**Include recipe** embeds the settings as a text chunk. Source EXIF and GPS
are always stripped. Use **+** below thumbnails to mark photos, or mark
the loaded page. **Apply as variants** copies the current recipe to the
marked originals in a single transaction. **Export marked** uses the active
recipe of each photo. Choose a *new folder name* in the save panel. The
worker numbers files, refuses replacements and reports each result under
**Details**. Cancel stops pending work and keeps completed files.

## Formats and storage

JPEG and PNG work on all platforms. On macOS, Core Image adds HEIC, TIFF
and camera RAW formats supported by the OS. Limits are 96 MiB encoded,
16,384 pixels per dimension and 36 MP in the portable decoder or 64 MP
in Core Image. Embedded RGB ICC profiles are converted to the working space.
Untagged images assume sRGB. Alpha is composited onto white.

The app keeps one full linear source per editor and uses smaller previews
(480 px while dragging, 1,100 px settled). Export and loupe use original
pixel coordinates. All use the same spectral kernel. The grain pattern
in a reduced preview can differ from the full-resolution export.
The film stocks approximate an appearance. See [data provenance](../../../crates/moonframe-photo/profiles/CHANGELOG.txt).

The provider sends only private replies to the shown activity in its window.
Temporary JPEGs live in Moonframe's image cache. Other mods that know the
random path can read them. Closing drops the previews. A forced exit may
leave cache files. The database and imported originals live under `photo`
in Moonframe's state directory. Keep this directory private.

## Development

The starter includes the `photo` feature. To build and activate from a checkout:

```sh
cargo build --locked -p moonframe-app --bin moonframe
target/debug/moonframe app link apps/simple --yes
target/debug/moonframe --profile simple mod link examples/plugins/film-lab --yes
target/debug/moonframe --profile simple simple://app/film-lab
```

Profile data is adapted from [Spektrafilm](https://github.com/andreavolpato/spektrafilm)
by Andrea Volpato and distributed under [CC BY-SA 4.0](../../../crates/moonframe-photo/profiles/FILM_DATA_LICENSE.txt).
The packed profiles are checked in. Regenerate them with the data from
[Bloom ea8b81e](https://github.com/almonk/bloom/tree/ea8b81e/data).

```sh
python3 -B crates/moonframe-photo/profiles/spectral.py ~/code/bloom/data
MOONFRAME=$PWD/target/debug/moonframe just test-plugins film-lab
cargo test --locked -p moonframe-photo
cargo test --locked -p moonframe-photo --config 'profile.test.package.moonframe-photo.opt-level=3' -- --include-ignored --nocapture
```

The optional tests create 20,000 directory entries and time generated RGB
charts. Preview timings exclude window delivery, decoding and presentation.
