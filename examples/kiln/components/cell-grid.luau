-- A grid of small rounded squares, one per thing that lives and dies: each
-- cell is a letter, and the letter picks its look. One `ui.cells`, with a
-- ring over the square that is picked.

type Look = { color: string, scale: number? }

type Props = {
	cells: string,
	columns: number,
	pitch: number,
	gap: number?,
	looks: { [string]: Look },
	picked: number?,
}

return component {
	title = "Cell Grid",
	category = "Data",
	icon = "layout-dashboard",
	description = "Hundreds of small squares, each in the look its letter names: a fleet's machines, jobs or sandboxes at a glance.",
	when = "Live state of up to about a thousand things, one square each. For levels over days use `heat-grid`.",
	props = {
		["cells"] = "one letter per square, row by row",
		["columns"] = "squares in a row",
		["pitch"] = "pixels from one square to the next",
		["gap"] = "pixels of it left empty (default 3)",
		["looks"] = "by letter: { color, scale? (0 to 1: a smaller square in the middle) }",
		["picked"] = "a square to ring, from 1",
	},
	styles = {
		[".cell-grid-ring"] = { border = "all", border_color = "#ffffff", radius = 5 },
	},
	example = {
		cells = "aabasab.xaabaan.",
		columns = 8,
		pitch = 18,
		looks = {
			a = { color = "accent" },
			b = { color = "accent/80" },
			s = { color = "warning" },
			n = { color = "#ffffff", scale = 0.5 },
			x = { color = "muted-foreground/50" },
			["."] = { color = "muted-foreground/10" },
		},
	},

	build = function(props: Props)
		local pitch, columns = props.pitch, props.columns
		local gap = props.gap or 3
		-- `ui.cells` draws squares of a pixel and up.
		local size = math.max(1, pitch - gap)
		local picked = props.picked
		return ui.column {
			gap = "none",
			shrink = false,
			ui.cells {
				cells = props.cells,
				columns = columns,
				size = size,
				gap = gap,
				radius = size * 0.24,
				looks = props.looks,
			},
			picked and ui.row {
				class = "cell-grid-ring",
				float = {
					top = (picked - 1) // columns * pitch - gap / 2,
					left = (picked - 1) % columns * pitch - gap / 2,
				},
				width = pitch,
				height = pitch,
			},
		}
	end,
}
