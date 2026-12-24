-- Weather's page in Settings. The panel's mod keeps the unit and says it on a
-- topic; the provider keeps the places. This shows both, and tells them what
-- to change.

local icon_button = use "icon-button"
local section = use "section"
local segmented = use "segmented"
local settings_row = use "settings-row"

type State = {
	fahrenheit: boolean,
	-- A search was sent from here: the panel's own results are not shown.
	looking: boolean,
}

local function place(one: any): Element
	return settings_row {
		title = one.name,
		description = if one.region ~= "" then one.region else nil,
		icon_button { icon = "x", size = "small", tooltip = `Remove {one.name}`, msg = { remove = one.id } },
	}
end

local function found(one: any): Element
	return settings_row {
		title = one.name,
		description = if one.region ~= "" then one.region else nil,
		ui.button { "Add", small = true, variant = "outline", msg = { add = one.id } },
	}
end

return mod<<State>> {
	region = "settings",
	title = "Weather",
	subscribe = { "weather/units" },
	styles = {
		[".weather-settings"] = { padding = { 16, 24 }, gap = 20 },
		[".weather-settings-note"] = { size = "small", color = "muted-foreground" },
	},

	init = function(previous: any)
		return { fahrenheit = previous ~= nil and previous.fahrenheit == true, looking = false }
	end,

	update = function(state, msg)
		if type(msg) ~= "table" then
			return
		elseif msg.topic == "weather/units" and msg.value then
			state.fahrenheit = msg.value.fahrenheit == true
		elseif msg.unit then
			return state, { { to = "weather", msg = { unit = msg.unit } } }
		elseif msg.look and type(msg.value) == "string" then
			-- Sent on Enter only: what is half typed goes nowhere.
			state.looking = msg.value ~= ""
			return state, { { to = "provider:weather", msg = { search = msg.value } } }
		elseif msg.add then
			state.looking = false
			return state, { { to = "provider:weather", msg = { add = msg.add } } }
		elseif msg.remove then
			return state, { { to = "provider:weather", msg = { remove = msg.remove } } }
		end
	end,

	view = function(state, app)
		local weather: any = app.weather or {}
		local places: { any } = {}
		for _, one in weather.places or {} do
			table.insert(places, place(one))
		end
		local results: { any } = {}
		if state.looking then
			for _, one in weather.found or {} do
				table.insert(results, found(one))
			end
			if weather.found and #results == 0 then
				table.insert(results, ui.text { "No place of that name.", class = "weather-settings-note" })
			end
		end
		return ui.column {
			class = "weather-settings",
			grow = true,
			scroll = true,
			section {
				title = "Forecast",
				settings_row {
					title = "Temperature",
					segmented {
						small = true,
						options = { { id = "c", label = "Celsius" }, { id = "f", label = "Fahrenheit" } },
						selected = if state.fahrenheit then "f" else "c",
						event = "unit",
					},
				},
			},
			section {
				title = "Places",
				ui.input { id = "weather-settings-place", placeholder = "Add a city, then Enter", submit = { look = true } },
				weather.error and ui.text { weather.error, class = "weather-settings-note" },
				ui.column { gap = "none", shrink = false, table.unpack(results) },
				ui.column { gap = "none", shrink = false, table.unpack(places) },
			},
		}
	end,
}
