type Props = { steps: { { state: string } }, color: string? }

return component {
	title = "Progress segments",
	category = "Simple",
	icon = "list-checks",
	description = "One segment per step in its original order.",
	when = "A helper or job reports progress on a known set of steps.",
	props = { steps = "Steps with state checked, said, now or next", color = "Current step color" },
	example = { steps = { { state = "checked" }, { state = "now" }, { state = "next" } } },
	build = function(props: Props)
		local out: { Element } = {}
		for _, step in props.steps do
			local fill = if step.state == "checked" then "success" elseif step.state == "said" then "success/45" elseif step.state == "now" then props.color or "accent" else "muted-foreground/20"
			table.insert(out, ui.row { grow = true, width = 0, height = 4, style = { background = fill, radius = 2 } })
		end
		return ui.row { style = { gap = 2 }, shrink = false, table.unpack(out) }
	end,
}
