-- What the app gives a window as `app`: here, the places a trip-map's card
-- looks up. The photos are in site/simple/live/trip/, from Wikimedia Commons;
-- the card shows who took each.
local APP: any = { places = { found = {} } }
for _, one in {
	{ place = "Half Moon Bay", lat = 37.4636, lon = -122.4286, about = "Cliffs, a long beach, and a harbor full of fishing boats.", photos = {
		{ src = "trip/half-moon-bay.webp", by = "Elena.laps, CC BY-SA 4.0", page = "https://commons.wikimedia.org/wiki/File:View_of_the_coastal_cliffs_in_Half_Moon_Bay,_California.jpg" },
	} },
	{ place = "Santa Cruz", lat = 36.9741, lon = -122.0308, about = "A surf town with a wooden roller coaster on the beach. Natural Bridges is at its west end.", photos = {
		{ src = "trip/natural-bridges.webp", by = "Dvortygirl, CC BY-SA 3.0", page = "https://commons.wikimedia.org/wiki/File:Natural_bridges_state_beach_Santa_Cruz_California.jpg" },
		{ src = "trip/santa-cruz-harbor.webp", by = "Don DeBold, CC BY 2.0", page = "https://commons.wikimedia.org/wiki/File:Boats_in_Santa_Cruz_Harbor_(6868331295).jpg" },
	} },
	{ place = "Monterey", lat = 36.6002, lon = -121.8947, about = "An old harbor town on a wide bay, with a well-known aquarium on Cannery Row.", photos = {
		{ src = "trip/monterey.webp", by = "Matt Thornhill, CC0", page = "https://commons.wikimedia.org/wiki/File:Monterey,_United_States_(Unsplash_M8T7TMl5OHs).jpg" },
		{ src = "trip/monterey-harbor.webp", by = "Smatprt, Public domain", page = "https://commons.wikimedia.org/wiki/File:DowntownMonterey%26Harbor.jpg" },
	} },
	{ place = "Carmel", lat = 36.5552, lon = -121.9233, about = "A small town of cottages above a white beach.", photos = {
		{ src = "trip/carmel.webp", by = "Chris Leipelt, CC0", page = "https://commons.wikimedia.org/wiki/File:Carmel_by_the_Sea_Coastline_(Unsplash)_(cropped).jpg" },
	} },
	{ place = "Bixby Bridge", lat = 36.3714, lon = -121.9019, about = "A concrete arch from 1932, high over a canyon on Highway 1. Park at the pullout north of it.", photos = {
		{ src = "trip/bixby.webp", by = "Gustavo Gerdel, CC BY-SA 4.0", page = "https://commons.wikimedia.org/wiki/File:Bixby_Bridge_por_Gustavo_Gerdel.jpg" },
	} },
	{ place = "Big Sur", lat = 36.2704, lon = -121.8081, about = "Where the mountains meet the sea: redwoods, cliffs, and not much phone signal.", photos = {
		{ src = "trip/big-sur.webp", by = "Joseph Plotz, CC BY-SA 3.0", page = "https://commons.wikimedia.org/wiki/File:Big_Sur_Coast_California.JPG" },
		{ src = "trip/big-sur-2.webp", by = "Veryniceusername, CC BY-SA 4.0", page = "https://commons.wikimedia.org/wiki/File:Bigsur_2023.jpg" },
	} },
	{ place = "McWay Falls", lat = 36.1577, lon = -121.672, about = "A waterfall that lands on a beach. A short path leads to the view over it.", photos = {
		{ src = "trip/mcway.webp", by = "Thomson200, CC0", page = "https://commons.wikimedia.org/wiki/File:McWay_Falls_Aug_2019_3.jpg" },
	} },
	{ place = "San Simeon", lat = 35.6852, lon = -121.168, about = "Elephant seals on the beach, and Hearst Castle on the hill above.", photos = {
		{ src = "trip/san-simeon.webp", by = "Sanjay Acharya, CC BY-SA 4.0", page = "https://commons.wikimedia.org/wiki/File:Northern_Elephant_Seal_rookery_at_San_Simeon.jpg" },
	} },
} do
	APP.places.found[`{one.place}:{one.lat},{one.lon}`] = one
end
