-- Memory is resident memory in whole megabytes (1024 * 1024 bytes).

-- A chat's program, its agent and all they started.
export type Chat = {
	-- The folder it works in, as `app.chat` has it.
	cwd: string,
	memory: number,
	processes: number,
}

export type Published = {
	available: boolean,
	reason: string?,
	-- Whether it looks often (see `Message`).
	watching: boolean?,
	-- The sum of the others.
	total: number?,
	-- The app's own process.
	app: number?,
	-- What the app started, but the chats and this provider.
	helpers: number?,
	helper_count: number?,
	chats: { Chat },
}

-- "watch" looks often, while the figures are read; "rest" seldom. All
-- windows share it: one that still shows the figures says "watch" again once
-- `watching` is false.
export type Message = "watch" | "rest"
