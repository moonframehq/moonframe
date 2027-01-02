-- An empty field leaves the agent's tools unchanged. After launch the target
-- belongs to the remote chat, independent of this computer's sharing menu.
type Props = {
	machine: string,
	worker: string?,
	bound: boolean?,
}

return component {
	title = "Chat Worker",
	category = "Data",
	icon = "server",
	description = "Choose a worker by ID when starting a remote chat, or show the one bound to it.",
	when = "Above a remote chat composer in the app shell.",
	props = {
		machine = "the name of the computer running the agent",
		worker = "the worker ID entered or saved",
		bound = "show a saved worker without an editor",
	},
	example = { machine = "Studio", worker = "linux-1" },

	build = function(props: Props)
		if props.bound then
			return ui.text {
				`Only worker_exec runs on worker {props.worker}. The agent runs on {props.machine}.`,
				size = "small", tone = "muted", wrap = true,
			}
		end
		return ui.column {
			gap = "small",
			ui.row {
				align = "center", gap = "small",
				ui.text { "Worker ID", weight = "medium", size = "small" },
				ui.input { id = "worker-id", grow = true, value = props.worker or "", change = "worker-id", placeholder = "Optional" },
			},
			ui.text {
				`Only worker_exec uses the worker. The agent and its usual tools run on {props.machine}.`,
				size = "small", tone = "muted", wrap = true,
			},
		}
	end,
}
