-- One window: its file is put in WINDOWS.now, and its state goes out with
-- every drawing, so the next edit of the file can start from it.
local shown: any = nil
local state: any = nil
local link: string? = nil

local function part(msg: any)
	local inner = msg.msg
	-- What the page adds to a message, such as a slider's value, is beside it.
	if type(inner) == "table" then
		for key, value in msg do
			if key ~= "part" and key ~= "msg" then
				inner[key] = value
			end
		end
	end
	local one = live[msg.part]
	if one then
		local now, sends = one.update(parts[msg.part], inner, one.props)
		parts[msg.part] = now or parts[msg.part]
		for _, send in sends or {} do
			link = if send.to == "app:open" then send.msg else link
		end
	end
end

sheprd.mod {
	update = function(_, msg)
		if msg.open then
			parts = msg.state and msg.state.parts or {}
			shown = WINDOWS.now()
			state = shown.init(msg.state)
		elseif type(msg.send) == "table" and msg.send.part then
			part(msg.send)
		elseif msg.send ~= nil and shown.update then
			shown.update(state, msg.send)
		end
		local tree, open = shown.view(state, APP), link
		state.parts, link = parts, nil
		return nil, { sheprd.send("draw", json {
			tree = tree,
			link = open,
			tab = shown.tab,
			state = state,
			styles = if msg.open then STYLES else nil,
		}) }
	end,
	view = function()
		return nil
	end,
}
