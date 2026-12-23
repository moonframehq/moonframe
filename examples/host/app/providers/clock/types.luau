-- What `app.clock` holds, and what mods may send `provider:clock`: this
-- app's own, in place of the built-in clock's.

-- New each second.
export type Published = {
	-- "14:05:09".
	time: string,
	-- Seconds counted since the start, or the last reset.
	ticks: number,
}

export type Message = { reset: boolean }
