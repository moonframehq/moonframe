-- A briefing (plans/commonplace.md 7.3): the agent's HTML report beside its
-- companion note, drawn by `ui.html` (litehtml: no scripts, no network, laid
-- out off the UI thread). A `note:` link or a `[[link]]` reaches the drawing
-- mod as its `link` message; an http(s) link opens in the browser. A bar
-- above it names the briefing and turns to its companion note (sources,
-- prompt and summary) and back.

return component {
	title = "Briefing Page",
	category = "Commonplace",
	icon = "newspaper",
	description = "An agent's HTML briefing, shown by ui.html, with a bar to read its companion note instead.",
	when = "A briefing's companion note open in Commonplace (the notes provider's `note` view carries `briefing`). For a note use `note-page`.",
	props = {
		id = "the HTML view's id; one per place the page shows",
		note = "the notes provider's `note` view: { path, title, info = { props }, briefing = { html } | { too_large } }",
		companion = "true while the companion note shows instead",
		toggle = "the message the bar's button sends to show the other one",
	},
	styles = {
		[".briefing-bar"] = { gap = 8, padding = { 8, 14 }, border = "bottom", border_color = "border" },
		[".briefing-title"] = { weight = "semibold" },
	},
	example = {
		id = "example",
		note = {
			path = "briefings/2026-12-22-sleep.md",
			title = "2026-12-22-sleep",
			info = { props = { type = "briefing" } },
			briefing = { html = "<h1>Sleep and memory</h1><p>See <a href=\"note:Welcome\">Welcome</a>.</p>" },
		},
	},

	build = function(props: any)
		local note: any = props.note or {}
		local briefing: any = note.briefing or {}
		local props_of: any = (note.info or {}).props or {}
		local title = props_of.title or note.title or "Briefing"
		local body = if briefing.html
			then ui.html { id = props.id or "briefing", html = briefing.html, link = { msg = "link" }, grow = true }
			else ui.column {
				grow = true,
				align = "center",
				justify = "center",
				ui.text { "This briefing is too large to show here.", class = "muted" },
			}
		-- With the companion showing, only the bar is left: it takes its own
		-- height and leaves the rest to the note below it.
		return ui.column {
			grow = not props.companion,
			gap = "none",
			ui.row {
				class = "briefing-bar",
				align = "center",
				shrink = false,
				ui.icon { "newspaper", class = "muted" },
				ui.row { grow = true, gap = "none", ui.text { tostring(title), class = "briefing-title", truncate = true } },
				props.toggle and ui.button {
					if props.companion then "Briefing" else "Sources & summary",
					icon = if props.companion then "newspaper" else "file-text",
					variant = "ghost",
					small = true,
					msg = props.toggle,
				},
			},
			not props.companion and body,
		}
	end,
}
