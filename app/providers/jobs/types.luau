-- What `app.jobs` holds, and what a plugin's mods may send `provider:jobs`.

-- Not which jobs there are, as every mod reads `app`.
export type Published = {
	available: boolean,
}

export type Day = "mon" | "tue" | "wed" | "thu" | "fri" | "sat" | "sun"

-- Whose job it is: what the page of all jobs names one with.
export type Named = { plugin: string, mod: string, name: string }

-- A job is the mod's own, by its name: 1 to 64 of a-z, A-Z, 0-9, `-`, `_` and
-- `.`. Asked for again unchanged, it stays as it is, so ask from `init`.
-- `missed` says what comes of times the app was closed at: one run, `"once"`,
-- or none, `"skip"`. `data` comes back with each run, up to 15 KB.
-- What may be left out is `read`, or the solver wants it named.
export type Message =
	-- Every so many seconds, from 60 to 30 days.
	{ schedule: string, every: number, read data: any?, read missed: ("once" | "skip")?, read id: any? }
	-- At a time of day, "09:00", on some days or all, where the user is or in
	-- `zone` ("Europe/Paris").
	| { schedule: string, daily: string, read days: { Day }?, read zone: string?, read data: any?, read missed: ("once" | "skip")?, read id: any? }
	-- Once, in unix seconds.
	| { schedule: string, at: number, read data: any?, read missed: ("once" | "skip")?, read id: any? }
	| { cancel: string, read id: any? }
	-- Ends a run. One that failed, or not ended in 10 minutes, comes again.
	| { done: string, read id: any? }
	| { failed: string, attempt: number, read error: string?, read id: any? }
	-- Only from the app's own mods in `[settings] managers`.
	| { show: boolean }
	| { pause: Named }
	| { resume: Named }
	| { delete: Named }

-- `{ job = Run }`, to the `update` of the mod that asked, in one window.
export type Run = {
	name: string,
	-- What `done` or `failed` names. The same at each attempt.
	run: string,
	-- When it was due, in unix seconds.
	due: number,
	-- From 1 to 5.
	attempt: number,
	-- Seconds since `due`, when that is a minute or more.
	late: number?,
	data: any?,
}

-- What a message is answered.
export type Reply = {
	-- "schedule", "cancel", "done", "failed", or "refused" for none of these.
	jobs: string,
	id: any?,
	ok: boolean,
	error: string?,
	-- Of a `schedule`: the job, when it is next due, and whether the user
	-- paused it, which only they undo.
	name: string?,
	next: number?,
	paused: boolean?,
}
