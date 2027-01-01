-- Links to Simple (`schemes` in its moonframe.toml): `simple://app/<id>` opens
-- an app of the activity bar, `simple://saved/<id>` a saved UI beside a new
-- chat. `simple://window/<id>` is what an installed one's launcher opens
-- (components/install-app): the host opens its window, so one heard here has
-- none any more, and shows in Simple as the other two would. It hears them on `app/url` and asks the shell to `go` there, as a
-- window does (components/app-go checks that the app or saved UI is there).
--
-- Any web page or app can open a link, so it carries no more than that: a
-- link never starts an agent, sends a prompt or changes a setting, and
-- whatever else it holds (a query, another path) is dropped. It draws
-- nothing. components/copy-link copies a link to one.

type Props = { id: string? }

-- What a link may name: an app's mod (`schedules`, `window-12`) or a saved
-- UI (`saved-3`).
local ID = "^%w[%w_%-%.]*$"
local MAX_ID = 128
local KINDS = { app = true, saved = true, window = true }

-- The shell's `{ go = ... }` for `link`, if it is one Simple opens.
local function target(link: any): any
	if type(link) ~= "table" or type(link.path) ~= "string" then
		return nil
	end
	-- `simple://app/x` has the host `app`; `simple:/app/x` has none.
	local whole = if type(link.host) == "string" then `{link.host}{link.path}` else link.path
	local kind, id = string.match(whole, "^/?(%l+)/([^/]+)/?$")
	if not kind or not KINDS[kind] or not id or #id > MAX_ID or not string.match(id, ID) then
		return nil
	end
	if kind == "window" then
		kind = if string.match(id, "^saved%-") then "saved" else "app"
	end
	return { [kind] = id }
end

return component {
	title = "Simple Links",
	category = "Simple",
	icon = "link",
	description = "Opens the app or saved UI a `simple://` link names.",
	when = "Simple's shell only: it sends `{ go = { app } }` or `{ go = { saved } }` to the shell.",
	props = {},
	example = { id = "example" },

	init = function()
		return {}
	end,

	subscribe = { "app/url" },

	update = function(state, msg)
		if type(msg) ~= "table" or msg.topic ~= "app/url" then
			return nil
		end
		local go = target(msg.value)
		if not go then
			return nil
		end
		return state, { { to = "parent", msg = { go = go } } }
	end,

	build = function()
		return ui.row {}
	end,
}
