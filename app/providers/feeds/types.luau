-- What `app.feeds` holds, and what mods may send `provider:feeds`.

export type Feed = {
	id: string,
	title: string,
	-- "example.com": where it is from.
	host: string,
	-- "https://example.com": its site, never a page of it.
	site: string?,
	unread: number,
	-- Why it could not be fetched last time.
	error: string?,
}

export type Entry = {
	id: string,
	-- Its feed's id.
	feed: string,
	title: string,
	excerpt: string,
	author: string?,
	-- Unix seconds.
	time: number,
	read: boolean,
	starred: boolean,
}

export type Published = {
	available: boolean,
	-- Why it is not available.
	error: string?,
	refreshing: boolean,
	unread: number,
	feeds: { Feed },
	-- Newest first: a share of each feed's newest, and the starred.
	entries: { Entry },
}

-- Each is answered `{ reply = id or the action, action, ok, error? }`, `add`
-- with `feed`, `followed` with `address` and `feed` when one is followed there,
-- and `open` with `article`.
export type Message =
	{ add: string, id: string? }
	| { followed: string, id: string? }
	| { open: string, id: string? }
	| { read_all: boolean | string, id: string? }
	| { refresh: boolean, id: string? }
	| { remove: string, id: string? }
	| { star: string, on: boolean, id: string? }
	| { unread: string, id: string? }

-- What `open` answers with, as `article`.
export type Article = {
	id: string,
	feed: string,
	title: string,
	author: string?,
	time: number,
	link: string?,
	html: string,
	text: string,
}
