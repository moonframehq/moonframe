-- The mark of a worktree's state, in the set the user picked: working,
-- blocked (it needs them), done (finished while they were away) or idle.
-- `still` draws working with a shape of its own rather than a stopped
-- spinner, so it is not told by its color alone.

local status_dot = use "status-dot"

type Props = { set: string?, status: string, still: boolean? }

local OUTLINE = { working = "circle-dashed", blocked = "circle-alert", done = "circle-check", idle = "circle" }
local INNER = { working = "ellipsis", blocked = "circle-alert", done = "check", idle = "minus" }

local function drawn(set: string?, status: string, still: boolean?): Element
	local spins = status == "working" and not still
	local spinner = spins and ui.icon { name = "loader-circle", spin = true, class = { "worktree-mark-icon", "worktree-mark-working" } }
	if set == "outline" then
		return spinner or ui.icon { name = (OUTLINE :: any)[status], class = { "worktree-mark-icon", `worktree-mark-{status}` } }
	elseif set == "tiles" then
		return ui.row {
			class = { "worktree-mark-tile", `worktree-mark-tile-{status}` },
			width = 18,
			height = 18,
			align = "center",
			justify = "center",
			if spins
				then ui.icon { name = "loader-circle", spin = true, class = { "worktree-mark-inner", "worktree-mark-working" } }
				else ui.icon { name = (INNER :: any)[status], class = { "worktree-mark-inner", `worktree-mark-{status}` } },
		}
	elseif set == "solid" then
		return spinner or ui.row {
			class = { "worktree-mark-solid", `worktree-mark-solid-{status}` },
			width = 14,
			height = 14,
			align = "center",
			justify = "center",
			if status == "blocked"
				then ui.text { "!", class = "worktree-mark-glyph" }
				else status ~= "idle" and ui.icon { name = (INNER :: any)[status], class = "worktree-mark-glyph" },
		}
	end
	if status == "working" and still then
		return ui.row { class = "worktree-mark-ring", width = 10, height = 10, align = "center", justify = "center", ui.row { class = "worktree-mark-core", width = 4, height = 4 } }
	end
	return status_dot { status = status, size = "small", spin = spins }
end

return component {
	title = "Worktree Mark",
	category = "Status",
	icon = "circle-dot",
	description = "A worktree's state as a dot, a solid or outlined sign, or a tile, moving or still.",
	when = "The Worktrees plugin's rows and its page of settings. Elsewhere use `status-dot`.",
	props = {
		["set"] = "dots (default) | solid | outline | tiles",
		["status"] = "working | blocked | done | idle",
		["still"] = "nothing moves: working has a shape of its own",
	},
	styles = {
		[".worktree-mark-icon"] = { size = 14 },
		[".worktree-mark-inner"] = { size = 12 },
		[".worktree-mark-working"] = { color = "warning" },
		[".worktree-mark-blocked"] = { color = "danger" },
		[".worktree-mark-done"] = { color = "success" },
		[".worktree-mark-idle"] = { color = "muted-foreground" },
		[".worktree-mark-tile"] = { radius = 5 },
		[".worktree-mark-tile-working"] = { background = "warning/20" },
		[".worktree-mark-tile-blocked"] = { background = "danger/20" },
		[".worktree-mark-tile-done"] = { background = "success/20" },
		[".worktree-mark-tile-idle"] = { background = "muted-foreground/15" },
		[".worktree-mark-solid"] = { radius = 999 },
		[".worktree-mark-solid-working"] = { background = "warning" },
		[".worktree-mark-solid-blocked"] = { background = "danger" },
		[".worktree-mark-solid-done"] = { background = "success" },
		[".worktree-mark-solid-idle"] = { background = "muted-foreground/40" },
		[".worktree-mark-glyph"] = { size = 10, weight = "bold", color = "background" },
		[".worktree-mark-ring"] = { radius = 999, border = "all", border_color = "warning" },
		[".worktree-mark-core"] = { radius = 999, background = "warning" },
	},
	example = { set = "tiles", status = "blocked" },

	build = function(props: Props)
		return ui.row { width = 18, height = 18, shrink = false, align = "center", justify = "center", drawn(props.set, props.status, props.still) }
	end,
}
