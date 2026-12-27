-- What `app.shared` holds, and what mods may send `provider:shared`.

-- Each mod's documents by its name, then each document by its name:
-- `app.shared["trip"].plan`. A document is a table of what the mod set in it;
-- every table in it has an `_id`, which names it in a path however the list
-- around it changed since.
export type Published = { [string]: { [string]: { [string]: any } } }

-- A path: keys in tables and 1-based positions in lists, from the document's
-- root, or from a table's `_id`: `{ "stops", 2, "done" }`, `{ stop._id, "done" }`.
export type Path = { string | number }

-- `doc` names one of the sending mod's own documents: 1 to 64 of a-z, 0-9,
-- '-' and '_'. With `id`, the mod hears back `Reply`.
export type Message =
	-- A key or a list's item; nil removes a key. Tables become shared tables.
	{ doc: string, set: Path, value: any, id: any? }
	-- Into a list, at `at` (1-based), or last.
	| { doc: string, insert: Path, value: any, at: number?, id: any? }
	-- Within a list.
	| { doc: string, move: Path, from: number, to: number, id: any? }
	-- A key or a list's item.
	| { doc: string, remove: Path, id: any? }
	-- Every document of a mod, as its chat is deleted. Only for a mod in
	-- `[settings] managers`; the reply says how many it `removed`.
	| { forget: string, id: any? }

export type Reply = {
	reply: any,
	ok: boolean,
	error: string?,
	-- For `forget`: how many documents went.
	removed: number?,
}
