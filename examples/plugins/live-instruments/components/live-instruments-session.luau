-- A pane covered by Simple's full-size chat stays mounted but isn't drawn.
-- Only a real layout of a new sample can renew the short engine lease.
return component {
	title = "Live Instruments Session",
	category = "Simple",
	icon = "eye",
	description = "Stops the synthetic test card when its monitor goes away.",
	when = "Only inside the guarded activity.",
	props = {},
	example = { id = "example" },
	guarded = "alone",

	init = function()
		return {}
	end,

	update = function(_: any, msg: any, props: any)
		if props.session and props.drawn and type(msg) == "table" and msg.drawn == props.drawn
			and type(msg.width) == "number" and msg.width > 0 then
			return nil, { { to = "provider:signalbench", msg = { session = props.session, drawn = props.drawn } } }
		end
	end,

	leave = function(_: any, props: any)
		if props.session then
			return { { to = "provider:signalbench", msg = { stop = props.session } } }
		end
		return nil
	end,

	build = function(props: any)
		return ui.row {
			float = { top = 0, left = 0, right = 0 }, height = 1, scroll = "x", scrollbar = false,
			measure = props.drawn and { drawn = props.drawn },
		}
	end,
}
