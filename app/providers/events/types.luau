-- What `app.events` holds, and what mods may send `provider:events`.

-- Nothing of what is published: every mod reads `app`.
export type Published = {
	available: boolean,
	-- Why not, when it isn't.
	error: string?,
}

-- One with an `id` is answered, without one only if it failed. `read`, or the
-- type checker refuses a message that leaves out what may be.
export type Message =
	-- Adds an event to your own stream, `<your mod>/<publish>`. A `key` the
	-- stream knows adds nothing, so a retry is safe.
	{ read publish: string, read data: unknown, read key: string?, read id: (string | number)? }
	-- From `init`, at each launch. `from` counts the first time only.
	| { read follow: string, read from: ("now" | "start")?, read id: (string | number)? }
	-- Handled up to `seq`: the next one comes.
	| { read ack: string, read seq: number, read id: (string | number)? }
	-- Stops, and forgets the place.
	| { read unfollow: string, read id: (string | number)? }
	-- For a page of the app's own only: the newest events of every stream, told
	-- as `{ log = Log }` now and as they change, until `{ show = false }`.
	| { read show: boolean | LogQuery }

type LogQuery = {
	-- Each word is in the event's data, its stream's name or its package.
	read find: string?,
	read stream: string?,
	read limit: number?,
	-- Instead of the list, who published to whom in the last so many days (30
	-- at most): the `flow` of `ui.agent_map { show = "flow" }`.
	read flow: number?,
	-- The one to tell whole.
	read open: { read stream: string, read seq: number }?,
}

-- An event, as its follower hears it: `{ event = Event }`. It comes again
-- until it is acknowledged.
export type Event = {
	-- `<mod>/<name>`.
	stream: string,
	-- Its number in the stream, from 1.
	seq: number,
	-- The mod that published it.
	by: string,
	-- When, in unix seconds.
	at: number,
	data: any?,
	-- 1 the first time it is told.
	attempt: number,
	-- Events before it that the stream no longer kept.
	missed: number?,
	-- Events set aside so far, not acknowledged in eight times.
	aside: number?,
}

-- What a mod hears back.
export type Heard = {
	-- `aside` is told by itself: the event `seq` was passed over.
	events: "publish" | "follow" | "ack" | "unfollow" | "aside" | nil,
	id: any?,
	ok: boolean?,
	error: string?,
	stream: string?,
	-- The event's number; for `follow`, the last one handled.
	seq: number?,
	-- The key was known, and nothing was added.
	again: boolean?,
	aside: number?,
	event: Event?,
}
