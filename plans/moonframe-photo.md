# Moonframe Photo

Film Lab is the optional Simple activity for Moonframe Photo. The reusable
`photo-editor` and `photo-roll` components are delivered with the plugin.
The stages below record the implementation plan. The checkpoint records what
shipped in this worktree, where the design changed and what still needs
hardware validation. Cabinet and a standalone app are potential consumers
of the components.

## 1. Portable Film Lab

1. Add a feature-gated Rust crate and register a native `photo` provider. Include
   Film Lab in Simple's plugin catalogue, disabled initially. Start the provider
   on first use. Keep the renderer independent of GPUI and Luau.
2. Use a guarded activity and one session per window. Issue random, single-use
   picker tokens. Require the window's token and the host's file grant before
   opening a JPEG or PNG. Check encoded size, dimensions and decoded memory
   before allocating. Apply EXIF orientation. Assume sRGB and flatten alpha
   on white. Keep the original pixels unchanged for export.
3. Show a fitted preview, stock selector, exposure, contrast, grain, original
   comparison and reset. Use Simple theme tokens, compact controls and a
   scrollable inspector. Keep the previous preview during development. Coalesce
   slider updates to one outstanding render and the newest pending recipe.
   Keep requests private to the activity and do no work on idle ticks.
4. Derive compact spectral data from credited Spektrafilm profiles. Integrate
   negative transmission against paper sensitivity and then print transmission
   against viewing functions. For reversal film, view the slide directly.
   Precompute this colour transform on a sampled RGB cube for CPU throughput.
   Interpolate per pixel. Keep spatial effects such as grain outside the cube.
   Label approximations explicitly. Include a monochrome study for comparison.
5. Cache only bounded, randomly named previews under Moonframe's image cache
   for `ui.image`. Keep file operations on the provider worker. Use a fresh
   picker grant for each full-size PNG, encode to a sibling temporary file,
   and publish without overwriting an existing file. Never automatically save
   or modify the input. Release session data on window close.
6. Verify source orientation, invalid inputs, different film responses,
   reproducible grain, denied paths, protected originals, full-size export,
   activity startup, picker cancellation and slider backpressure. Measure the
   engine separately from presentation. Check both themes in a real window.

The prototype's 8-bit sRGB preview is for trying the workflow. No camera RAW,
embedded ICC conversion, persistent albums or claim of calibrated film matching
in this phase. Export contains developed pixels only, without original EXIF.

## 2. Colour and GPU parity

- Add a versioned recipe with source fingerprint, crop in upright fractions,
  exposure in stops, illuminant, stock and paper IDs plus profile revisions,
  push, contrast, halation radius in microns and grain seed. Record a complete
  recipe per undo step. Collapse a drag into one step. Preserve unknown newer
  versions read-only. Key caches by source revision, recipe, viewport and output
  colour space. Never treat a serialized source path as a file grant.
- Establish a CPU reference on linear float patches. Use standard observer
  functions and measured illuminants. Test neutral ramps, saturated patches,
  clipping and skin tones against reference renders and photographed charts.
  Record profile provenance and distinguish approximations from measurements.
- On Mac, decode with Core Image and CIRAWFilter into linear RGBA16F. Respect
  ICC, white balance, highlight headroom and orientation. Compare LibRaw and
  colour management options for Linux and Windows before adding RAW there.
- Implement Metal compute passes for exposure, diffusion, red halation,
  inter-layer inhibition, density-dependent grain, development, printing and
  gamut mapping. Sample 380–780 nm every 10 nm. Validate the GPU against the
  reference with grain disabled. Keep intermediate textures on the GPU,
  reuse scratch buffers and measure peak resident memory. Tile large exports
  with overlap for blur kernels. Seed grain in full-resolution image space so
  a crop, loupe and full frame agree. Use the same graph for preview and export.
- Reuse moonframe-frames and the macOS video surface with linear-p3 frames.
  Add an event-driven still mode that sleeps until a new frame or geometry
  change. Use guides for crop lines, host overlays for comparison and pixel
  probes for inspection. Measure copies before considering IOSurface sharing.
  Keep the CPU path for machines without this surface.
- Split interactive, thumbnail and export queues. Reject obsolete generations
  before dispatch and presentation. Render a reduced image during gestures,
  refine on release and render only the visible region at 100%. Suspend hidden
  previews. Move expensive codecs and GPU work into an isolated helper if
  memory or fault isolation warrants it.

## 3. Library and product surfaces

- Index explicitly granted folders on a background worker. Use SQLite tables
  for originals, variants, recipes, collections, membership, ratings and tags.
  Track file identity separately from path, handle offline volumes and
  relinking, and test migrations and backup recovery before library import.
- Apply Cabinet's viewport-driven thumbnail scheduling. Page metadata and
  request only visible tiles plus a short prefetch margin. Cancel obsolete
  decodes, bound memory and disk caches, and invalidate changed files. Exercise
  a 20,000-image folder including corrupt files and rapid scroll reversals.
- Build a virtualized grid and filmstrip, keyboard culling, side-by-side
  comparison, histogram, loupe and batch recipe application. Add GPS browsing
  using ui.map with explicit location privacy controls. Treat Photos,
  removable volumes and ImageCaptureCore as separate opt-in import sources.
  Copy to staging, verify content and deduplicate before committing an import.
- Expose a reusable photo-editor component after the private workflow is stable.
  Scope any agent access to explicit selections and reviewable recipes. Require
  confirmation for writes. Keep source paths, coordinates and previews out of
  global snapshots and logs. Provide cancelable batch exports with a conflict
  policy, metadata controls, tagged sRGB/P3 output and per-item results.

## Release gates

Measure cold open, warm stock changes, rapid slider input, pan at 100%, export,
memory and idle wakeups on a named Mac and Linux machine. Record source size,
preview size, display scale, build profile and p50/p95. Compare the same Simple
build with Film Lab disabled and enabled. Use frame logs and Perfetto alongside
worker timings. Target an 8.33 ms UI frame budget at 120 Hz, p95 interactive
preview under 16 ms and settled preview under 100 ms on the reference Mac.
These are targets to validate. Reject changes that redraw hidden activities,
block input during export or retain an unbounded history of preview textures.
Test clean installs, offline launch, missing features, window isolation, close
during export and a full disk before enabling by default.

## Baseline from the portable prototype

The [Film Lab instructions](../examples/plugins/film-lab/README.md) cover
building, activation, table regeneration and the benchmark. The first
implementation used a private Rust provider and Luau activity. The Portra
400 and Velvia 100 tables used spectral sampling at generation time. Tri-X
400 used Kodak sensitivity and density measurements. All three approximated
the result with a 17³ cube. Source pixels were held in RAM until the photo
or window closed. The viewer used temporary JPEGs and exported PNGs.

On Linux, AMD Ryzen 9 9950X3D, with the photo crate optimized at level 3,
32 iterations per generated 16:9 chart, one worker and a shared host:

| Long edge | CPU development p50 | Including JPEG cache p50 | Including JPEG cache p95 |
| --- | ---: | ---: | ---: |
| 480 px during drag | 3.02 ms | 5.30 ms | 6.23 ms |
| 1,100 px settled | 14.60 ms | 24.74 ms | 26.08 ms |

These compare the same engine at two resolutions. There was no earlier
photo renderer in Simple. The measurements exclude the UI, display and
input latency. Real-window verification on Linux covered the picker, stock
changes, a slider drag and refinement, comparison and a 3,840 × 2,160 PNG
export. The original JPEG compared byte-for-byte equal after export. Mac
and Windows verification and the release gates above remain open.

## Implementation checkpoint

### Phase 1 · Simple

The starter build includes the photo feature and Simple offers Film Lab
as an optional plugin. The native provider is lazy, guarded and private to
the originating window. The activity sends one development request at a time
and retains the latest drag value. A release always requests a settled render.
A remount abandons an interrupted drag. The system picker registers the
canonical selection against a single-use ticket bound to the window and
action. Cancellation, closure and remount invalidate outstanding tickets.
Each window owns a sleeping worker with a bounded queue. New selections
supersede queued navigation and the activity ignores stale generations.
The [user guide](../examples/plugins/film-lab/README.md) covers activation,
the edit workflow, import, export, recovery and reproducible checks.

### Phase 2 · Development

- The initial RGB cubes have been retired. A single C++/Metal kernel runs on
  linear RGB for samples, interactive preview, settled preview, loupe and PNG.
  Film-layer sensitivity is pre-integrated over an RGB spectral basis for
  daylight and tungsten. Per-pixel negative transmission, paper exposure and
  viewing use 41 bands at 10 nm. Reversal film skips the paper exposure.
  The input RGB cannot recover the object's actual reflectance spectrum.
- Recipe v1 and profile v1 include the normalized crop, output colour space,
  paper, seed, push/pull and spatial controls. The sensor long edge models
  36 mm. A separable-weight 5 × 5 neighbourhood estimates diffusion and red
  spill. Density noise, interlayer inhibition and contrast are approximations.
  Profile regeneration and provenance are in `crates/moonframe-photo/profiles`.
- The renderer bounds scratch space by dispatching overlapping horizontal
  strips. The source and final image are still held in RAM. Crop and loupe
  render only the requested rectangle and share full-frame grain coordinates.
  The previous preview is reusable within its immutable project when the
  viewport dimensions and complete recipe match. The 100-state undo history
  contains recipes. Two JPEG generations, swatches, a loupe and a pending
  review are retained at most. A crash can leave orphaned cache files.
  The worker registers dimensions while each JPEG lives. The renderer
  bypasses path and header lookups, sweeps retired decodes on the next
  preview draw and caps its private GPUI cache at 40 images per window.
- Portable decoding handles JPEG and PNG with orientation and RGB ICC
  conversion. macOS adds Core Image, CIRAWFilter and a Metal compute path
  with worker-local scratch buffers. Metal falls back to CPU if unavailable.
  The display receives an immutable linear P3 half-float ring when possible.
  Still readers park on idle and wake on source, view or geometry changes.
  The current implementation copies the finished strip back to host memory.
  IOSurface sharing, a separate codec process and non-Apple RAW decoding
  remain follow-up options.

### Phase 3 · Library

- Catalogue schema 1 uses SQLite WAL, SHA-256 original IDs, path/revision
  hints, ratings, tags, album membership and numbered variants. Recognized
  photos regain their edits when reopened at a new path. Reopen a folder to
  refresh locations. A disconnected file fails locally. Unknown recipes
  remain read-only. Each editor saves against its own variant number and
  exact stored recipe bytes inside an immediate transaction. Concurrent edits
  to that revision fail explicitly. Switching prepares the full preview before
  changing the active number. Backup uses a staged SQLite snapshot.
- Folder indexing, thumbnails and export have separate workers. The activity
  virtualizes in pages of 16, with no speculative page reads. Thumbnail
  channels are replaced per page. Late results cannot update a new page.
  The filmstrip and contact sheet share marks bound to the displayed content
  ID. A batch verifies those IDs against the files on disk and applies
  variants in one transaction. Exports freeze the selected recipes, verify
  file contents again, and check cancellation between strips and before
  publication. A completed output survives cancellation of the rest.
- Photos and camera imports on macOS use PhotosUI and ImageKit's
  ImageCaptureCore device browser. Other platforms use the system file
  or folder picker. Imports verify staged bytes before publishing each
  original. The copy is content-addressed. GPS is opt-in per library.
  Only explicit recipe text can be brought in from an agent. A preview
  and an Apply button separate a proposal from the catalogue write.

### Measurements and remaining gates

Linux, AMD Ryzen 9 9950X3D, shared host. Cargo test with the photo crate at
opt-level 3, C++ at level 3 and other dependencies in the test profile.
One serial run of the ignored benchmarks. The 32 preview samples include RGB
encoding and JPEG caching. Workflow rows use 20 fresh projects on a single
1920 × 1080 generated JPEG with warm filesystem caches. The histogram and
catalogue write are included in a stock change. The benchmark excludes GPUI
delivery, compositor latency and physical display refresh.

| Operation | p50 | p95 |
| --- | ---: | ---: |
| 480 px development and JPEG | 15.1 ms | 16.1 ms |
| 1,100 px development and JPEG | 72.4 ms | 84.6 ms |
| Open, decode, samples and preview | 148.8 ms | 192.3 ms |
| Change stock | 63.3 ms | 77.8 ms |
| Develop a 420 × 320 loupe | 12.4 ms | 18.2 ms |
| Render and save a 1920 × 1080 PNG | 540.2 ms | 612.2 ms |

The synthetic 20,000-entry folder took 61.7 ms to index and 66.8 ms including
page reversals and a search. It uses hard links to a small test image plus
corrupt entries, so it measures directory and scheduling costs on warm storage.
Linux window checks used Xvfb at 1440 × 900, software rendering and both
themes. They covered ratings and recipes after relaunch, two full-size PNGs,
a cancelled nine-item batch, a loupe and a proposed edit.

### Preview lifetime regression check

Run two fresh Simple profiles back to back under Xvfb at 1440 × 900 with
software rendering, a development build and the photo crate at opt-level 3.
Open the same 11-photo folder and select the 3840 × 2160 bluebells JPEG.
Click across Exposure 200 times at about six clicks per second. Pause for
one second every 20 clicks and sample the main process's proportional set
size from `/proc/PID/smaps_rollup`.

| Main process PSS | Before review fixes | With window-scoped previews |
| --- | ---: | ---: |
| On opening | 464 MiB | 461 MiB |
| After 100 clicks | 977 MiB | 653 MiB |
| After 200 clicks | 1,271 MiB | 712 MiB |

These are individual runs on a shared Linux host. They include allocator and
software GPU memory and exclude helper processes. The lower final footprint
does not establish a steady state. The cache tests separately exercise 500
unique resources and 300 edits. In a separate 40-click run, main-thread
`strace -e trace=%file` showed zero calls naming a preview JPEG.

### Cropped comparisons and display colour

Each development keeps the original comparison JPEG at the same resolution
and crop. Edits that preserve both can reuse it. A native still, a loupe and
an export share the highlight mapping in the selected output space. The Mac
surface receives linear Display P3 samples. The JPEG fallback converts to
sRGB and clips colours outside its gamut.

Two back-to-back serial runs of the same Linux worker benchmarks used the
settings above. The baseline was `ee3892abc`. The fixed build includes the
paired crop previews and shared colour mapping. Times below are p95 in ms.

| Operation | Before | After |
| --- | ---: | ---: |
| Open with samples | 121.7 | 123.8 |
| Warm stock change | 57.7 | 51.6 |
| 420 × 320 loupe | 14.2 | 11.8 |
| 1920 × 1080 PNG export | 492.3 | 502.6 |
| 480 px development and JPEG | 9.5 | 10.2 |
| 1,100 px development and JPEG | 54.1 | 58.1 |

The JPEG rows measure a single developed frame. The stock change reuses the
original. These runs do not isolate the extra JPEG cost of changing crop
bounds or establish a speedup on this shared host.

### Release gates

The preview p95 varied with host load and crossed 16 ms in the serial run.
Keep the activity optional. Mac build and device checks, Metal parity
(the conditional test requires a GPU), photographed colour charts, real
volume removal, disk-full injection, the Windows build, production memory
and frame traces, idle wakeups and the disabled/enabled comparison are still
release gates. No 120 Hz claim follows from the worker measurements.
