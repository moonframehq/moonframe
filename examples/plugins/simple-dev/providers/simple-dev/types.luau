-- Status of the isolated dev Simple instance, each check, and the latest
-- screenshot captured by the `simple-dev` process provider.

export type Tools = {
	just: boolean,
	cargo: boolean,
}

export type DevStatus = "building" | "running" | "stopped" | "failed"

export type DevInstance = {
	status: DevStatus,
	cwd: string,
	pid: number?,
	profile_dir: string?,
	log: string,
	duration_ms: number?,
	error: string?,
}

export type CheckId = "luau" | "size_sort" | "simple_tests"
export type CheckStatus = "running" | "passed" | "failed" | "stopped"

export type CheckRun = {
	id: CheckId,
	status: CheckStatus,
	cwd: string,
	command: string,
	duration_ms: number?,
	exit_code: number?,
	output: string,
}

export type ShotStatus = "running" | "done" | "failed"
export type ShotMode = "window" | "component"

export type Screenshot = {
	status: ShotStatus,
	mode: ShotMode,
	component: string?,
	cwd: string,
	path: string?,
	preview: string?,
	duration_ms: number?,
	output: string,
	error: string?,
}

export type Published = {
	available: boolean,
	reason: string?,
	tools: Tools,
	dev: DevInstance?,
	checks: { [string]: CheckRun },
	shot: Screenshot?,
	error: string?,
}

export type Message =
	| { action: "launch_dev", cwd: string }
	| { action: "stop_dev" }
	| { action: "run_check", check: CheckId, cwd: string }
	| { action: "stop_check", check: CheckId }
	| { action: "screenshot", cwd: string, mode: ShotMode, component: string? }
	| { action: "clear_error" }
