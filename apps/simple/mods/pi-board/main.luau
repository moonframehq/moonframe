-- An app-owned example because confined windows cannot host a web view.
type State = { focus: string, revision: number }

return mod<<State>> {
	title = "Raspberry Pi 5",
	guarded = true,
	tab = { title = "Raspberry Pi 5", icon = "circuit-board", props = { chat = "right", width = 320 } },
	subscribe = { "simple/example" },

	init = function()
		return { focus = "board", revision = 0 }
	end,

	update = function(state: State, msg: any)
		if type(msg) == "table" and msg.topic == "simple/example" and msg.value and msg.value.id == "pi" then
			state.focus = msg.value.set.focus
			state.revision += 1
		end
		return state
	end,

	view = function(state: State, app: any, props: any)
		if not (props and props.shown) then
			return ui.column {}
		end
		if not (app.capabilities and app.capabilities["web-view"]) then
			return ui.column {
				ui.text { "Raspberry Pi 5" },
				ui.text { "The 3D model needs Simple with web views on macOS.", tone = "muted" },
				ui.text { "I²C · Pin 3 is SDA (GPIO 2). Pin 5 is SCL (GPIO 3)." },
				ui.text { "Display · Micro HDMI 0 is closest to the USB-C power port." },
			}
		end
		return ui.column {
			grow = true,
			gap = "none",
			ui.web_view {
				id = "pi",
				folder = "web",
				data = { focus = state.focus, revision = state.revision, dark = app.dark },
				outline = "Interactive Raspberry Pi 5 with port close-ups, cable insertion and a searchable 40-pin header.",
			},
		}
	end,
}
