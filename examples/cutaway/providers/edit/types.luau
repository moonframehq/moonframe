-- What the `edit` provider publishes, as `app.edit`, and the messages it
-- takes (crates/moonframe-edits).

export type Step = {
	label: string,
	-- "you", or the agent that made it.
	by: string,
}

export type Published = {
	-- The edit, as `ui.tracks`'s `document` takes it; nil for an edit too
	-- big to share as a table, which comes as `document_json` instead: its
	-- JSON in parts of at most 1 MiB, as `ui.tracks` takes it.
	document: any?,
	document_json: { string }?,
	revision: number,
	path: string?,
	dirty: boolean,
	can_undo: boolean,
	can_redo: boolean,
	undo_label: string?,
	redo_label: string?,
	history: { Step },
	duration: number,
	error: string?,
	error_seq: number,
	playhead: number,
	selected: { string },
	-- A selection too big to share as a list, as JSON text; `selected` is
	-- then empty.
	selected_json: string?,
}

export type Message = {
	apply: any?,
	label: string?,
	by: string?,
	undo: boolean?,
	redo: boolean?,
	seek: number?,
	select: { string }?,
	new: { name: string?, fps: number?, width: number?, height: number? }?,
	load: any?,
	open: string?,
	save: (boolean | string)?,
}
