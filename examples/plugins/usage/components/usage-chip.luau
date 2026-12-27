-- One AI service's plan usage, sized for a status line, in one of four looks.
-- The `usage` mod draws one per service it shows; its settings page draws
-- each look with sample numbers so the user can pick one.

local pill = use "pill"
local status_dot = use "status-dot"

export type Look = "detailed" | "tightest" | "pills" | "quiet"
-- The most `detailed` shows, however much room there is; nil for all of it.
export type Size = "medium" | "small" | "tiny"

type Props = {
	-- A service as `app.usage.providers` lists it. Nil only for `quiet`,
	-- which then draws its calm mark.
	provider: any?,
	look: Look?,
	size: Size?,
	-- Text under the pointer, for the calm mark: what each service is at.
	tooltip: string?,
}

-- How many windows `detailed` names; the sheet lists the rest.
local WINDOWS = 2

local function percent(fraction: number): string
	return `{math.floor(fraction * 100 + 0.5)}%`
end

-- The text's tone: none while it is fine.
local function tone(provider: any): ("danger" | "warning")?
	return if provider.severity == "critical" then "danger" elseif provider.severity == "warning" then "warning" else nil
end

-- A thin track filled to `fraction`.
local function bar(fraction: number, width: number, hot: boolean)
	return ui.row {
		class = "track",
		width = width,
		height = 4,
		gap = "none",
		ui.row { class = if hot then { "fill", "fill-hot" } else "fill", width = math.clamp(fraction, 0, 1) * width, height = 4 },
	}
end

local function mark(provider: any)
	if provider.icon then
		return ui.icon { name = provider.icon, class = "status-text" }
	end
	return ui.text { provider.name, class = "status-label" }
end

-- What a service with no usage percentage says instead; nil when it has one,
-- even beside a balance.
local function plain(provider: any): string?
	if provider.used ~= nil then
		return nil
	end
	local balance = provider.balances and provider.balances[1]
	if balance then
		return `{balance.label}: {balance.text}`
	elseif provider.access then
		return "Allow access"
	elseif provider.error then
		return "Unavailable"
	end
	return "No usage yet"
end

-- The window nearest its limit: the one `provider.used` comes from.
local function nearest(provider: any): any
	local found = nil
	for _, window in provider.windows or {} do
		if window.used and (found == nil or window.used > found.used) then
			found = window
		end
	end
	return found
end

-- Its tightest window, with when that window resets.
local function tightest(provider: any): string
	local window = nearest(provider)
	local reset = window and window.resets_in and ` · resets {window.resets_in}` or ""
	return `{provider.name} {percent(provider.used or 0)}{reset}`
end

-- Where each size starts in `detailed`'s versions.
local FROM: { [string]: number } = { medium = 2, small = 3, tiny = 4 }

-- Its versions from the widest to the narrowest: the row draws the first
-- that fits (`fit`).
local function detailed(provider: any, size: Size?)
	local parts = {}
	for index, window in provider.windows do
		if index > WINDOWS then
			break
		end
		parts[index] = window.label
	end
	local function version(text: string?, metered: boolean)
		return ui.row {
			align = "center",
			gap = "small",
			shrink = false,
			mark(provider),
			metered and bar(provider.used, 28, provider.severity ~= "normal"),
			text and ui.text { text, class = "status-text" },
		}
	end
	local words = plain(provider)
	if words then
		-- No percentage to fall back to: its mark alone, then.
		local whole = if #parts > 0 then table.concat(parts, " · ") else words
		return ui.row { fit = "one", align = "center", version(whole, false), version(nil, false) }
	end
	local window = nearest(provider)
	local used = percent(provider.used)
	local words_at: { string } = {
		if #parts > 0 then table.concat(parts, " · ") else used,
		if window then window.label else used,
		used,
	}
	local versions: { Element } = {}
	for index = FROM[size or ""] or 1, #words_at do
		-- With one limit, two sizes say the same: each version costs a layout.
		if words_at[index] ~= words_at[index + 1] then
			table.insert(versions, version(words_at[index], true))
		end
	end
	table.insert(versions, version(used, false))
	return ui.row { fit = "one", align = "center", table.unpack(versions) }
end

local function compact(provider: any)
	local text = plain(provider)
	return ui.row {
		align = "center",
		gap = "small",
		mark(provider),
		not text and bar(provider.used, 36, provider.severity ~= "normal"),
		if text
			then ui.text { text, class = "status-text" }
			else ui.text { percent(provider.used), size = "small", tone = tone(provider) },
	}
end

local function quiet(provider: any?, tooltip: string?)
	if not provider then
		return ui.row {
			align = "center",
			gap = "small",
			tooltip = tooltip,
			ui.icon { name = "gauge", class = "status-text" },
			status_dot { status = "online", size = "small" },
		}
	end
	return ui.row {
		align = "center",
		gap = "small",
		mark(provider),
		ui.text { plain(provider) or tightest(provider), size = "small", tone = tone(provider) },
	}
end

return component {
	title = "Usage Chip",
	category = "Data",
	icon = "gauge",
	description = "One AI service's plan usage for a status line: detailed (bar and two windows), tightest (a meter), pills, or quiet (a dot until it nears its limit).",
	when = "In a status line, one per service from `app.usage`. For a whole limit window with its reset and pace, in a sheet, use `usage-bar`.",
	props = {
		["provider"] = "a service from `app.usage.providers`; nil draws `quiet`'s calm mark",
		["look"] = "detailed (default), tightest, pills or quiet",
		["size"] = "the most `detailed` shows: medium (one window), small (a bar and a percentage) or tiny (the percentage); it takes a smaller one by itself in a `fit` row short of room",
		["tooltip"] = "text under the pointer for the calm mark",
	},
	example = {
		look = "pills",
		provider = { id = "claude", name = "Claude", icon = "agent-claude", used = 0.42, severity = "normal", windows = {}, balances = {} },
	},

	build = function(props: Props)
		local provider, look = props.provider, props.look or "detailed"
		if look == "quiet" then
			return quiet(provider, props.tooltip)
		elseif not provider then
			return ui.row {}
		elseif look == "tightest" then
			return compact(provider)
		elseif look == "pills" then
			local text = plain(provider)
			return pill {
				icon = provider.icon,
				label = text or percent(provider.used),
				tone = tone(provider) or "neutral",
				tooltip = if text then provider.error else tightest(provider),
			}
		end
		return detailed(provider, props.size)
	end,
}
