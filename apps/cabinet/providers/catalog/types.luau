-- What the catalog provider publishes as `app.catalog`, and what it takes.

export type Chip = { id: string, field: string, label: string, text: string }

export type Root = {
	path: string,
	-- "new", "queued", "scanning", "paused", "ready" or "partial".
	state: string,
	scan: number,
	-- Freshness watermark: when the last scan ended (epoch seconds).
	scanned_at: number?,
	entries: number,
	incomplete: boolean,
	reason: string?,
	visited: number?,
	scanned_label: string,
	visited_label: string,
	progress: number?,
	max_entries: number?,
}

export type Coverage = { root: string, scanned_at: number?, incomplete: boolean, reason: string?, state: string }

export type Result = {
	path: string,
	name: string,
	parent: string,
	kind: string,
	ext: string,
	size: number,
	size_label: string,
	mtime: number,
	mtime_label: string,
	dir: boolean,
	root: string,
}

export type Search = {
	id: any,
	request: any,
	query: string,
	chips: { Chip },
	rest: string,
	notes: { string },
	scope: string?,
	limit: number,
	-- "no_root", "empty", "counting", "ready" or "error".
	state: string,
	results: { Result },
	total: number?,
	total_capped: boolean?,
	more: boolean,
	coverage: { Coverage },
	incomplete: boolean,
	error: string?,
}

export type Node = {
	name: string,
	path: string,
	logical: number,
	allocated: number,
	items: number,
	dir: boolean,
	hardlinks: number,
	sparse: number,
	allocated_label: string,
	logical_label: string,
}

export type Storage = {
	request: any,
	path: string,
	root: string?,
	state: string,
	nodes: { Node },
	other: { count: number, logical: number, allocated: number, allocated_label: string }?,
	total: { logical: number, allocated: number, items: number, allocated_label: string, logical_label: string }?,
	coverage: { Coverage }?,
	incomplete: boolean?,
	notes: { string }?,
	error: string?,
}

export type Change = { kind: string, path: string, from: string?, size: number, dir: boolean, at: number, scan: number, at_label: string, day: string, size_label: string }
export type ScanInfo = { id: number, at: number, at_label: string, complete: boolean, entries: number, gap: number?, reason: string?, overflow: number }

export type History = {
	request: any,
	path: string,
	root: string?,
	state: string,
	items: { Change },
	more: boolean?,
	scans: { ScanInfo },
	since: number?,
	coverage: { Coverage }?,
	incomplete: boolean?,
	notes: { string }?,
	error: string?,
}

export type Published = {
	available: boolean,
	version: number,
	roots: { Root },
	-- The root being scanned and the entries seen so far.
	busy: { root: string, entries: number }?,
	error: string?,
	limits: { max_entries: number, max_seconds: number, max_depth: number },
	excludes: { string },
	search: Search?,
	storage: Storage?,
	history: History?,
}

export type Message = {
	add_root: string?,
	max_entries: number?,
	excludes: { string }?,
	rescan: string?,
	remove_root: string?,
	clear_history: string?,
	seen: string?,
	cancel: boolean?,
	search: { id: any?, query: string, scope: string?, limit: number? }?,
	storage: { path: string }?,
	history: { path: string, since: any?, limit: number? }?,
}
