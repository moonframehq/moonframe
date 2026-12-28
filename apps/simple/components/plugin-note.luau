-- What Simple says as it goes to a plugin (components/plugin-show): which one,
-- what it opened, the plugin's own words, and the way back. It stays until the
-- user closes it or goes elsewhere: they may be in Settings as it comes.

local simple_once = use "simple-once"
local toasts = use "toasts"

type Note = { n: number, title: string, said: boolean, opened: string?, text: string?, place: string?, header: string?, back: { current: number? }? }

type Props = { note: Note }

return component {
	title = "Plugin Note",
	category = "Simple",
	icon = "bell",
	description = "Says what opened for a plugin that was turned on, with Back.",
	when = "Simple's shell only: it hears `{ shown_note }`: `back`, `close`, or `landed` as one in the header is drawn.",
	props = {
		["note"] = "what `plugin-show` keeps in the shell's state",
	},
	example = { note = { n = 1, title = "Crew is on", said = true, opened = "Opened Home", text = "Give an agent one thing to look after.", back = {} } },

	build = function(props: Props)
		local note = props.note
		return ui.row {
			width = 0,
			shrink = false,
			-- Its panel opens once the header is there.
			note.header and simple_once { id = `landed-{note.n}`, msg = { shown_note = "landed" } },
			note.said and toasts {
				event = "shown_note",
				place = note.place,
				items = {
					{
						id = "close",
						level = "success",
						icon = true,
						source = note.opened,
						title = note.title,
						body = note.text,
						full = true,
						action = if note.back then { label = if note.back.current then "Back to chat" else "Back", msg = { shown_note = "back" } } else nil,
					},
				},
			},
		}
	end,
}
