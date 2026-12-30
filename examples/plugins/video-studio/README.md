# Video Studio for Simple

Enable **Video Studio** (`video-studio`) in **Settings → Plugins**, then open
it from the activity bar. It needs a build with `tracks`. For a single quick
cut in a prompted window, keep using `clip-editor`.

1. **Import** local video or audio. Use **+** on a source to append it.
   **Auto** links picture and sound on available tracks. Pick a specific
   destination for a single track. Use **+ Track** to add another lane.
2. Scrub the ruler. Drag clips to move them or drag an edge to trim.
   Shift-click to select several clips. Select one to swap with a neighbor
   or trim to the playhead. The toolbar offers blade, split, snapping,
   delete, ripple delete, markers, zoom and fit. Use the text field to add
   a title or caption, or select one to change its words.
3. **Save** through the system chooser before closing the window. **Open**
   reads Cutaway project JSON. Projects reference the original files by
   path. Keep them in place and treat the JSON as private.

The monitor follows the playhead with source time, titles and captions.
On macOS with browser support and FFmpeg installed, **Preview frame**
decodes one still on demand. Reimport a source after reopening a project
to authorize decoding it again. Without local ffprobe metadata, new clips
start at five seconds. Large projects that exceed the provider's table
budget keep the native timeline without the bin and monitor. There is
no continuous playback or movie export.

The guarded `video-studio#shown` activity starts `provider:edit` on demand.
With `private = true`, each window has its own in-memory edit and undo
history. The provider replies only to the requesting activity, never
publishes `app.edit`, and runs no agent mailbox. Each save needs a new
chooser grant. The activity uses no shared media player or preview cache.
