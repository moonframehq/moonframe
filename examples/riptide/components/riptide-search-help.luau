-- The `?` beside the search field: what it takes besides words. The torrent
-- provider reads these (crates/moonframe-torrent/src/search.rs); a key it
-- does not know is searched for as a word.

local HELP = table.concat({
	"Words match the name. Also:",
	"size:>1gb   ratio:<1   added:<7d   seeding:>72h",
	"tag:linux   cat:tv   tracker:host   private:yes",
	"state:stalled   \"a quoted phrase\"   -word (leaves out)",
	"an info hash (40 or 64 hex digits)",
	"A - before any condition turns it around.",
}, "\n")

return component {
	title = "Riptide search help",
	category = "Riptide",
	icon = "circle-help",
	description = "A question mark whose tooltip lists the conditions Riptide's search takes.",
	props = {},
	example = {},
	build = function(_props: any)
		return ui.row {
			shrink = false,
			tooltip = HELP,
			accessibility_label = "Search conditions",
			ui.icon { "circle-help", tone = "muted", size = "small" },
		}
	end,
}
