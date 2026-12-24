-- Asks the `memories` provider for memories by their ids, once, as it is
-- first drawn, and hands its parent the answer. `app.memories` lists only
-- the newest, and a view can't send, so `memory-lines` draws one, with an id
-- of its own for those it misses.

type Props = { id: string?, ids: { string }, to: string? }

return component {
	title = "Memory Find",
	category = "Agents",
	icon = "search",
	description = "Asks for memories `app.memories` is too short to list, once, and tells its parent; draws nothing.",
	when = "Inside a component that names memories by id, as `memory-lines` does.",
	props = {
		["id"] = "names it: one for each set of ids",
		["ids"] = "the memories to find; at most 100",
		["to"] = "where it asks (default \"provider:memories\")",
	},
	example = { id = "example", ids = { "1" }, to = "demo" },

	-- Whatever was kept: its parent starts knowing none.
	init = function(_previous: any, props: Props)
		return { asked = true }, { { to = props.to or "provider:memories", msg = { get = props.ids } } }
	end,

	update = function(state: any, msg: any): (any, { any }?)
		if type(msg) == "table" and msg.action == "get" then
			return state, { { to = "parent", msg = msg } }
		end
		return nil, nil
	end,

	build = function()
		return ui.row { width = 0, shrink = false }
	end,
}
