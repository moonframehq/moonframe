-- The Journal tab: what happened to a torrent, newest first. The torrent
-- provider keeps it in the server's statistics file
-- (crates/moonframe-torrent/src/details/journal.rs).

local table_view = use "table"

type Props = {
	journal: { any },
}

return component {
	title = "Riptide Journal",
	category = "Riptide",
	icon = "scroll-text",
	description = "What happened to a torrent: added, started, stopped and why, completed, moved, tracker errors.",
	example = {
		journal = {
			{ id = 3, ago = "2 min ago", icon = "shield-alert", tone = "warning", text = "Stopped: the VPN guard holds every torrent" },
			{ id = 2, ago = "1 h ago", icon = "circle-check", tone = "success", text = "Completed" },
			{ id = 1, ago = "3 h ago", icon = "plus", tone = "accent", text = "Added to /Volumes/Media/Films" },
		},
	},

	build = function(props: Props)
		local rows: { any } = {}
		for _, entry: any in props.journal do
			table.insert(rows, {
				id = entry.id,
				event = ui.row {
					align = "center",
					gap = "small",
					ui.icon { entry.icon, tone = entry.tone },
					ui.text { entry.text, truncate = true },
				},
				when = entry.ago,
			})
		end
		return table_view {
			id = "riptide-journal",
			grow = true,
			sortable = false,
			columns = {
				{ key = "event", title = "What happened" },
				{ key = "when", title = "When", width = 120, align = "right", muted = true },
			},
			rows = rows,
			empty = "Nothing yet: Riptide notes what happens from now on",
		}
	end,
}
