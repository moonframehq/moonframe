-- What the native `diskmap` provider publishes as `app.diskmap`, and what it takes.

export type Breadcrumb = { name: string, path: string }

export type HeaderBox = {
	left: number,
	top: number,
	width: number,
	height: number,
	px_h: number,
}

export type Tile = {
	name: string,
	path: string,
	dir: boolean,
	others: boolean,
	others_count: number,
	-- The row in `nodes` it is in, from 1.
	group: number?,
	depth: number,
	left: number,
	top: number,
	width: number,
	height: number,
	px_w: number,
	px_h: number,
	header: HeaderBox?,
	allocated: number,
	apparent: number,
	files: number,
	dirs: number,
	allocated_label: string,
	apparent_label: string,
	share: number,
	category: string,
	category_label: string,
	reclaimable: boolean,
	reclaim_kind: string?,
	reclaim_reason: string?,
	read_error: boolean,
}

export type Node = {
	name: string,
	path: string,
	dir: boolean,
	allocated: number,
	apparent: number,
	files: number,
	dirs: number,
	items: number,
	allocated_label: string,
	apparent_label: string,
	share: number,
	category: string,
	category_label: string,
	reclaimable: boolean,
	reclaim_kind: string?,
	reclaim_reason: string?,
	read_error: boolean,
}

export type Total = {
	allocated: number,
	apparent: number,
	files: number,
	dirs: number,
	items: number,
	allocated_label: string,
	apparent_label: string,
}

export type Volume = {
	total: number,
	free: number,
	available: number,
	important_available: number?,
	purgeable: number,
	headline: number,
	headline_kind: string,
	total_label: string,
	free_label: string,
	available_label: string,
	headline_label: string,
	purgeable_label: string,
	used_fraction: number,
}

export type Finding = {
	name: string,
	path: string,
	bytes: number,
	bytes_label: string,
	kind: string,
	reason: string,
}

export type Progress = {
	files: number,
	dirs: number,
	bytes: number,
	bytes_label: string,
	errors: number,
	active_path: string?,
}

export type Published = {
	available: boolean,
	-- "idle", "scanning", "ready", "canceled" or "error".
	state: string,
	-- "idle", "scanning", "fresh", "stale", "updating", "live", "cached", "canceled" or "error".
	freshness: string,
	scanning: boolean,
	root: string,
	requested_root: string?,
	root_name: string,
	focus: string,
	-- "allocated", "apparent" or "files".
	metric: string,
	max_depth: number,
	include_hidden: boolean,
	viewport: { width: number, height: number },
	breadcrumbs: { Breadcrumb },
	total: Total?,
	volume: Volume?,
	tiles: { Tile },
	nodes: { Node },
	other: { count: number, allocated: number, apparent: number, files: number, allocated_label: string, apparent_label: string }?,
	findings: { Finding },
	progress: Progress?,
	scanned_at: number?,
	-- The same to read, in local time: "Dec 28 at 10:28".
	scanned_label: string?,
	elapsed_ms: number?,
	errors: number,
	error_samples: { string },
	storage_mode: string?,
	notes: { string },
	error: string?,
}

export type Message = {
	scan: string?,
	focus: string?,
	rescan: any?,
	cancel: boolean?,
	close: boolean?,
	clear_cache: boolean?,
	metric: string?,
	max_depth: number?,
	include_hidden: boolean?,
	-- The folders at the top stand apart, each under its own name.
	groups: boolean?,
	-- Findings are only what can be had again: no worktrees nor experiments.
	reclaimable: boolean?,
	viewport: { width: number, height: number }?,
}
