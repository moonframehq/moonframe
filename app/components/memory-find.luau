-- Asks the `memories` provider once, as it is first drawn, and hands its
-- parent the answer. `app.memories` lists only the newest, and a view can't
-- send, so what shows older ones (`memory-lines`, the search in `memories`)
-- draws one of these with `app.memories.revision` in its id: once any memory
-- changes there is a new one, which asks again. Nothing polls.

type Props = { id: string?, ask: any, to: string? }

return component {
	title = "Memory Find",
	category = "Agents",
	icon = "search",
	description = "Asks for memories `app.memories` is too short to list, once, and tells its parent; draws nothing.",
	when = "Inside a component that shows older memories, as `memory-lines` does; put `app.memories.revision` in its id to ask again as they change.",
	props = {
		["id"] = "names it: one for each question, and revision",
		["ask"] = "what it asks the provider: `{ get = ids }`, at most 100, or `{ search = words }`",
		["to"] = "where it asks (default \"provider:memories\")",
	},
	example = { id = "example", ask = { get = { "1" } }, to = "demo" },

	-- Whatever was kept: its parent starts knowing none.
	init = function(_previous: any, props: Props)
		return { asked = true }, { { to = props.to or "provider:memories", msg = props.ask } }
	end,

	update = function(state: any, msg: any): (any, { any }?)
		if type(msg) == "table" and msg.reply ~= nil then
			return state, { { to = "parent", msg = msg } }
		end
		return nil, nil
	end,

	build = function()
		return ui.row { width = 0, shrink = false }
	end,
}
