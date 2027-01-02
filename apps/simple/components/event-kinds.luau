-- The services Simple can hear from: what each needs typed, and what to do on
-- its side so that it sends here. `event-sources` draws them.

export type Field = { id: string, title: string, about: string, hint: string?, secret: boolean?, needed: boolean? }

export type Kind = {
	id: string,
	name: string,
	icon: string,
	about: string,
	words: string,
	fields: { Field },
	steps: { string },
	-- Whether the user picks how it gets here, and where its secret goes if that
	-- is the relay.
	ways: boolean?,
	signs: string?,
}

type Props = { query: string?, id: string?, shows: boolean? }

local KINDS: { Kind } = {
	{
		id = "github", name = "GitHub Actions", icon = "brand-github",
		about = "Each run of your workflows, as it ends",
		words = "github actions ci builds runs workflows webhook events",
		fields = {
			{ id = "repos", title = "Repositories", about = "As owner/name, with spaces between.", hint = "acme/shop acme/docs", needed = true },
		},
		steps = {
			"On GitHub, open each repository's Settings → Webhooks → Add webhook. An organization's webhook covers all of its repositories at once.",
			"Set the payload URL and the secret below, and the content type to application/json.",
			"Choose “Let me select individual events” and tick only Workflow runs.",
		},
	},
	{
		id = "grafana", name = "Grafana", icon = "activity", ways = true,
		signs = "Put the secret below under the contact point's optional Webhook settings, as the HMAC signature's secret.",
		about = "Alerts, as they fire and clear",
		words = "grafana alerts alerting monitoring webhook events",
		fields = {
			{ id = "base", title = "Address", about = "Where you open Grafana. Used only to read alerts back.", hint = "https://grafana.example.com" },
			{ id = "token", title = "Token", about = "A service account's, with the Viewer role. With it, alerts that came and went while this computer was off are read back.", hint = "glsa_…", secret = true },
		},
		steps = {
			"In Grafana 12 or newer, open Alerting → Contact points → Add contact point, and choose Webhook.",
			"Paste the URL below.",
			"Use that contact point in your notification policy, then press Test.",
		},
	},
	{
		id = "cloudflare", name = "Cloudflare", icon = "cloud", ways = true,
		signs = "Put the secret below in the destination's Secret field.",
		about = "Its notifications: tunnels, certificates, attacks",
		words = "cloudflare notifications tunnel certificate webhook events",
		fields = {
			{ id = "account", title = "Account ID", about = "In the dashboard's address, after dash.cloudflare.com/.", hint = "32 letters and digits" },
			{ id = "token", title = "Token", about = "An API token with the account permission Notifications: Read. It reads back what was sent in the last 30 days.", secret = true },
		},
		steps = {
			"In the dashboard, open Notifications → Destinations → Webhooks → Create.",
			"Paste the URL below.",
			"Add that webhook to each notification you want to see here.",
		},
	},
	{
		id = "ntfy", name = "ntfy", icon = "bell",
		about = "Everything written to a topic",
		words = "ntfy topic push notifications events",
		fields = {
			{ id = "title", title = "Name", about = "What to call it here.", hint = "Backups" },
			{ id = "topic", title = "Topic", about = "One you have, or empty for a new one nobody can guess.", hint = "my-topic" },
			{ id = "server", title = "Server", about = "Your own, if not ntfy.sh.", hint = "ntfy.sh" },
			{ id = "token", title = "Token", about = "Only for a topic that asks for one.", hint = "tk_…", secret = true },
		},
		steps = {
			"Send to the address below: curl -d \"Backup done\" -H \"Title: Backup\" -H \"Tags: white_check_mark\" ADDRESS",
			"The tags warning, rotating_light or x open a problem; white_check_mark with the same title clears it.",
		},
	},
	{
		id = "webhook", name = "Webhook", icon = "link",
		about = "Anything that can send JSON to an address",
		words = "webhook generic json http uptime events",
		fields = {
			{ id = "title", title = "Name", about = "What to call it here.", hint = "Uptime" },
		},
		steps = {
			"Send a POST with JSON to the address below. “title”, “text”, “state” and “url” are read, as are the names most services use for them.",
			"A state such as “failed” or “down” opens a problem; “ok” or “resolved” with the same title clears it.",
			"Nothing is kept for it while Simple is closed. If that matters, have it write to an ntfy topic.",
		},
	},
}

local function picked(props: Props): { Kind }
	local query = string.lower(string.match(props.query or "", "^%s*(.-)%s*$") or "")
	local found: { Kind } = {}
	for _, kind in KINDS do
		local wanted = props.id == nil or props.id == kind.id
		if wanted and (string.find(kind.words, query, 1, true) or string.find(string.lower(kind.name), query, 1, true)) then
			table.insert(found, kind)
		end
	end
	return found
end

return component {
	title = "Event Kinds",
	category = "Simple",
	icon = "link",
	description = "The services whose builds, alerts and messages Simple can hear, with what setting each up takes.",
	when = "Inside `event-sources`, and where the connection catalogue counts what a search found.",
	props = {
		["query"] = "only those these words fit",
		["id"] = "only this one",
	},
	example = { shows = true },

	build = function(props: Props): any
		local found = picked(props)
		return if props.shows then ui.text { `{#found} services`, tone = "muted" } else found
	end,
}
