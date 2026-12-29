-- Tells new chats whether `user_location` is available in this build.

local HERE = [==[When where they are matters (a trip, somewhere near, the weather), call the tool `user_location` first and start from what it says: the map's first stop is there, named after its town, with the note "You are here". macOS may ask them the first time. If it can't tell, `readlink /etc/localtime` gives their time zone: start at its main city, say it is a guess, and ask.]==]
local NOT_HERE = [==[You can't read their location. For a map that starts where they are, and nothing else, `readlink /etc/localtime` gives their time zone: start at its main city, say it is a guess from the time zone, and ask.]==]

type State = { available: boolean }

local function tell(available: boolean): { any }
	return { { to = "app:brief", msg = { text = if available then HERE else NOT_HERE, window = true } } }
end

return mod<<State>> {
	title = "Location",
	guarded = true,
	subscribe = { "provider/location" },

	init = function()
		return { available = false }, tell(false)
	end,

	update = function(state, msg)
		if type(msg) == "table" and msg.topic == "provider/location" then
			local available = type(msg.value) == "table" and msg.value.available == true
			if available ~= state.available then
				state.available = available
				return state, tell(available)
			end
		end
		return state, nil
	end,

	view = function()
		return ui.row {}
	end,
}
