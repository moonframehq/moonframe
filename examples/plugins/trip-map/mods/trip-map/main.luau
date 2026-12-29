-- Tells new chats how to place `trip-map` in their windows.

local BRIEF = [==[- `use "trip-map"`: { id, stops = { { name, lat, lon, note?, place?, about?, warning?, facts?, link? } }, travel? = "car" | "bike" | "walk", title? }. Draws the roads and works out the driving times itself; don't write times.
  A stop with `place` gets a card over the map, with photos and a few words the app looks up itself. `place` is the name an encyclopedia has: `place = "Wilder Ranch State Park"`, with the trail in `note`. Give one to every place you suggest or they ask about (a park, a trail's park, a sight, a town to stay in), never to their home or where they are. The first one's card is open.
  Put what you find out on the card too: `facts = { { label = "Trail", value = "2.5 mi, easy" }, { label = "Hours", value = "8 am to sunset" }, { label = "Parking", value = "$10" } }`, `warning = "Backcountry trails are closed after the rain."`, `link` to the page it is from. Show the map first, then look things up and save the file again with them. In the chat, say why you picked it and what to decide; don't list again what the card shows. Use `tab = { title = "Map", icon = "map", props = { chat = "right", width = 360 } }`.]==]

return mod {
	title = "Trip Map",
	guarded = true,

	init = function()
		return {}, { { to = "app:brief", msg = { text = BRIEF, window = true } } }
	end,

	view = function()
		return ui.row {}
	end,
}
