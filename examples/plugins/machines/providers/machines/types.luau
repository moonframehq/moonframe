-- One of Sheprd's virtual machines, as `sheprd machine list` gives it.
export type Machine = {
	name: string,
	-- "running", "stopped", "suspended", "starting"…, as Sheprd says.
	state: string,
	cpus: number?,
	-- Gigabytes of memory, and of disk it takes.
	memory: number?,
	disk: number?,
	-- Its screen, such as "2560x1600".
	display: string,
	-- "unreserved", or who holds it.
	reservation: string,
	reserved: boolean,
}

export type Published = {
	available: boolean,
	reason: string?,
	-- "0 of 29 in use, 29 available".
	slots: string?,
	machines: { Machine },
	-- The command running now, such as "start default".
	busy: string?,
	-- What the last command that failed said.
	error: string?,
}

export type Message = { start: string } | { claim: string } | { release: string } | { suspend: string } | "refresh"
