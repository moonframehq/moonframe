
-- What each window keeps, by its name, across the edits of its file.
local kept: { [string]: any } = {}
local shown: any = nil
local name = ""

sheprd.mod {
	update = function(_, msg)
		if msg.open then
			name = msg.open
			shown = WINDOWS[`{name}-{msg.step}`]()
			kept[name] = shown.init(if msg.fresh then nil else kept[name])
		elseif shown and msg.send ~= nil then
			shown.update(kept[name], msg.send)
		end
		return nil, { sheprd.send("draw", json {
			tree = shown.view(kept[name], {}),
			tab = shown.tab,
			styles = if msg.open then STYLES else nil,
		}) }
	end,
	view = function()
		return nil
	end,
}
