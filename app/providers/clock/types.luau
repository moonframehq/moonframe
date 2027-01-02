-- What `app.clock` holds, and what mods may send `provider:clock`.

-- The user's own date, new at midnight, and as their clocks change.
export type Published = {
	-- "2026-12-24".
	today: string,
	-- Days from 1970-01-01 to today, to count days with.
	day: number,
	-- Seconds their clock is ahead of UTC, to write a unix time as they read it.
	zone: number,
}

-- `start` takes either; `ends`, in unix seconds, is the one a timer told, to
-- pick it up again after a restart.
export type Message =
	{ start: string, seconds: number }
	| { start: string, ends: number }
	| { stop: string }

-- What the mod hears back about its timer.
export type Heard = {
	-- The timer's name.
	clock: string,
	-- Seconds left: whole minutes, then each second of the last one.
	left: number?,
	ends: number?,
	stopped: boolean?,
	done: boolean?,
	-- Seconds since it ended, when the app was closed or the machine slept.
	late: number?,
	error: string?,
}
