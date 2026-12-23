-- What `app.weather` holds, and what mods may send `provider:weather`.

export type Day = {
	-- "2026-12-24", the place's own date.
	date: string,
	-- The WMO weather code (0 clear ... 99 thunderstorm with hail).
	code: number,
	-- Celsius.
	high: number,
	low: number,
	-- The chance of rain or snow, in percent.
	rain: number?,
}

export type Place = {
	id: number,
	name: string,
	-- "Lisbon District, Portugal".
	region: string,
	-- Nil until the first forecast.
	now: { code: number, celsius: number, day: boolean }?,
	days: { Day },
	-- Why the last read failed; the forecast before it stays.
	error: string?,
}

export type Found = { id: number, name: string, region: string }

export type Published = {
	places: { Place },
	-- What the last search found, nil once a place is picked.
	found: { Found }?,
	searching: boolean,
	error: string?,
}

-- `add` takes an id `found` lists; `refresh` reads the forecasts again.
export type Message = { search: string } | { add: number } | { remove: number } | { refresh: boolean }
