-- The forecast for the places you pick, in Simple's panel. The provider this
-- package brings (`app.weather`) asks Open-Meteo for it, and keeps the
-- places. Nothing looks up where you are.

local empty_state = use "empty-state"
local icon_button = use "icon-button"
local segmented = use "segmented"

type State = {
	query: string,
	adding: boolean,
	-- Degrees Fahrenheit.
	fahrenheit: boolean,
	-- The place whose days show.
	open: number?,
}

local WEEKDAYS = { "Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat" }

-- The WMO weather codes, up to each number.
local SKIES: { { upto: number, icon: string, night: string?, word: string } } = {
	{ upto = 0, icon = "sun", night = "moon", word = "Clear" },
	{ upto = 2, icon = "cloud-sun", night = "cloud-moon", word = "Partly cloudy" },
	{ upto = 3, icon = "cloudy", word = "Overcast" },
	{ upto = 48, icon = "cloud-fog", word = "Fog" },
	{ upto = 57, icon = "cloud-drizzle", word = "Drizzle" },
	{ upto = 67, icon = "cloud-rain", word = "Rain" },
	{ upto = 77, icon = "cloud-snow", word = "Snow" },
	{ upto = 82, icon = "cloud-rain-wind", word = "Showers" },
	{ upto = 86, icon = "cloud-snow", word = "Snow showers" },
	{ upto = 99, icon = "cloud-lightning", word = "Thunderstorm" },
}

local function sky(code: number, night: boolean): (string, string)
	for _, one in SKIES do
		if code <= one.upto then
			return if night then one.night or one.icon else one.icon, one.word
		end
	end
	return "cloud", "Unknown"
end

local function degrees(state: State, celsius: number): string
	return `{math.round(if state.fahrenheit then celsius * 9 / 5 + 32 else celsius)}°`
end

-- The day of the week of "2026-12-24", by Sakamoto's method.
local function weekday(date: string): string
	local year, month, day = string.match(date, "^(%d+)-(%d+)-(%d+)$")
	local y, m, d = tonumber(year), tonumber(month), tonumber(day)
	if not (y and m and d) then
		return date
	end
	local shift = { 0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4 }
	if m < 3 then
		y -= 1
	end
	return WEEKDAYS[(y + y // 4 - y // 100 + y // 400 + shift[m] + d) % 7 + 1]
end

-- What the settings page (`weather-settings`) shows; kept by the app.
local function units_now(state: State): any
	return { to = "topic:weather/units", msg = { fahrenheit = state.fahrenheit } }
end

local function day_row(state: State, day: any, first: boolean): Element
	local icon, word = sky(day.code, false)
	return ui.row {
		class = "weather-day",
		align = "center",
		ui.row { width = 48, ui.text { if first then "Today" else weekday(day.date) } },
		ui.icon { name = icon :: any, size = "small", tooltip = word },
		ui.text { if (day.rain or 0) >= 10 then `{day.rain}%` else "", class = "weather-rain" },
		ui.spacer(),
		ui.text { degrees(state, day.low), class = "weather-muted" },
		ui.row { width = 36, justify = "end", ui.text { degrees(state, day.high) } },
	}
end

local function card(state: State, place: any): Element
	local now, days = place.now, place.days or {}
	local icon, word = "cloud", if place.error then "No forecast" else "Reading the forecast…"
	if now then
		icon, word = sky(now.code, not now.day)
	end
	local today = days[1]
	local open = state.open == place.id
	local rows: { Element } = {}
	if open then
		for index, day in days do
			table.insert(rows, day_row(state, day, index == 1))
		end
	end
	return ui.column {
		class = "weather-place",
		key = `place-{place.id}`,
		gap = "small",
		shrink = false,
		msg = { open = place.id },
		ui.row {
			align = "center",
			ui.column {
				grow = true,
				gap = "none",
				ui.text { place.name, weight = "semibold", truncate = true, tooltip = place.region },
				ui.text { if today and now then `{word} · {degrees(state, today.low)} to {degrees(state, today.high)}` else word, class = "weather-muted", truncate = true },
			},
			ui.row {
				class = "weather-remove",
				icon_button { icon = "x", size = "small", tooltip = `Remove {place.name}`, msg = { remove = place.id } },
			},
			ui.icon { name = icon :: any, size = 22 },
			now and ui.text { degrees(state, now.celsius), class = "weather-now" },
		},
		#rows > 0 and ui.column { gap = "none", table.unpack(rows) },
		place.error and ui.text { place.error, class = "weather-muted" },
	}
end

local function result(place: any): Element
	return ui.column {
		class = "weather-found",
		gap = "none",
		shrink = false,
		msg = { add = place.id },
		ui.text { place.name, truncate = true },
		place.region ~= "" and ui.text { place.region, class = "weather-muted", truncate = true },
	}
end

return mod<<State>> {
	region = "right",
	title = "Weather",
	tab = { title = "Weather", icon = "cloud-sun" },

	styles = {
		[".weather-bar"] = { padding = { 10, 12, 6, 12 }, gap = 6 },
		[".weather-place"] = { padding = { 10, 12 }, radius = 10, background = "muted/50" },
		[".weather-place:hover"] = { background = "muted" },
		[".weather-now"] = { size = 24, weight = "light" },
		[".weather-muted"] = { size = "small", color = "muted-foreground" },
		[".weather-rain"] = { size = "small", color = "accent" },
		[".weather-day"] = { padding = { 3, 0 }, gap = 8 },
		[".weather-remove"] = { opacity = 0 },
		[".weather-place:hover .weather-remove"] = { opacity = 1 },
		[".weather-found"] = { padding = { 6, 12 }, radius = 8 },
		[".weather-found:hover"] = { background = "list-hover" },
		[".weather-foot"] = { padding = { 6, 12, 10, 12 } },
		[".weather-credit"] = { size = "small", color = "muted-foreground" },
	},

	init = function(previous: any)
		local state = previous or {}
		state.query = ""
		state.adding = false
		state.fahrenheit = state.fahrenheit == true
		return state, { units_now(state) }
	end,

	update = function(state, msg)
		if msg == "adding" then
			state.adding = not state.adding
			state.query = ""
			return state, { { to = "provider:weather", msg = { search = "" } } }
		elseif msg == "refresh" then
			return state, { { to = "provider:weather", msg = { refresh = true } } }
		elseif msg == "credit" then
			return state, { { to = "app:open", msg = "https://open-meteo.com/" } }
		elseif type(msg) ~= "table" then
			return
		elseif msg.typed then
			state.query = msg.value or ""
		elseif msg.look and type(msg.value) == "string" then
			-- Sent on Enter only: what is half typed goes nowhere.
			return state, { { to = "provider:weather", msg = { search = msg.value } } }
		elseif msg.add then
			state.adding = false
			state.query = ""
			state.open = msg.add
			return state, { { to = "provider:weather", msg = { add = msg.add } } }
		elseif msg.remove then
			return state, { { to = "provider:weather", msg = { remove = msg.remove } } }
		elseif msg.open then
			state.open = if state.open == msg.open then nil else msg.open
		elseif msg.unit then
			state.fahrenheit = msg.unit == "f"
			return state, { units_now(state) }
		end
	end,

	view = function(state, app)
		local weather = app.weather
		if not weather then
			return empty_state { icon = "cloud-sun", title = "Starting…" }
		end
		local places = weather.places or {}
		local adding = state.adding or #places == 0
		local rows: { Element } = {}
		if adding then
			for _, place in weather.found or {} do
				table.insert(rows, result(place))
			end
			if weather.found and #rows == 0 then
				table.insert(rows, ui.text { "No place of that name.", class = { "weather-found", "weather-muted" } })
			end
		else
			for _, place in places do
				table.insert(rows, card(state, place))
			end
		end
		return ui.column {
			grow = true,
			gap = "none",
			ui.row {
				class = "weather-bar",
				shrink = false,
				align = "center",
				if adding
					then ui.input {
						id = "place",
						grow = true,
						focus = state.adding,
						value = state.query,
						placeholder = "A city, then Enter",
						change = { typed = true },
						submit = { look = true },
					}
					else segmented {
						small = true,
						options = { { id = "c", label = "°C" }, { id = "f", label = "°F" } },
						selected = if state.fahrenheit then "f" else "c",
						event = "unit",
					},
				not adding and ui.spacer(),
				weather.searching and ui.icon { name = "loader-circle", size = "small", spin = true },
				not adding and icon_button { icon = "refresh-cw", size = "small", tooltip = "Read again", msg = "refresh" },
				#places > 0 and icon_button { icon = if adding then "x" else "plus", size = "small", tooltip = if adding then "Cancel" else "Add a place", msg = "adding" },
			},
			weather.error and ui.text { weather.error, class = { "weather-found", "weather-muted" } },
			if #rows > 0 or weather.searching or weather.error
				then ui.column { grow = true, scroll = true, gap = "small", style = { padding = { 0, 10 } }, table.unpack(rows) }
				else empty_state { icon = "cloud-sun", title = "Pick a place", message = "Type a city to see its week." },
			ui.row {
				class = "weather-foot",
				shrink = false,
				ui.row { class = "weather-credit", msg = "credit", ui.text { "Weather data by Open-Meteo.com" } },
			},
		}
	end,
}
