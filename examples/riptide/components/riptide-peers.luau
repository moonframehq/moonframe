-- The Peers tab: every connected peer with qBittorrent's flags (their
-- legend under the pointer), client, connection, encryption, progress,
-- relevance and what moved each way. A right-click copies an address or
-- asks to ban it; "Add peers" connects to addresses typed in (never for a
-- private torrent, whose peers come from its tracker alone). Ban and
-- Connect go straight to the torrent provider from the click; the drawing
-- mod (`to`) keeps only the open menu, the ban being asked and the typing.

local banner = use "banner"
local context_menu = use "context-menu"
local progress = use "progress"
local table_view = use "table"

type Props = {
	peers: { any },
	hash: string,
	private: boolean?,
	-- The peer whose menu is open, the peer a ban is asked for, and the
	-- addresses being typed (nil: the field is closed).
	menu: string?,
	ban: string?,
	adding: string?,
	to: string?,
}

local PROVIDER = "provider:torrent"

local LEGEND = table.concat({
	"D  downloading from them",
	"d  we want to, they refuse",
	"U  uploading to them",
	"u  they want to, we refuse",
	"K  they unchoked us, we are not interested",
	"?  we unchoked them, they are not interested",
	"O  optimistic unchoke",
	"S  snubbed",
	"I  incoming connection",
	"E  RC4 encryption · e  obfuscated handshake",
	"H  DHT · X  peer exchange · L  local discovery",
	"P  μTP",
}, "\n")

local function find(peers: { any }, id: string?): any
	for _, peer in peers do
		if peer.id == id then
			return peer
		end
	end
	return nil
end

local function header(props: Props): Element
	local count = #props.peers
	local adding = props.adding
	local parts: { any } = {
		ui.text { if count == 1 then "1 peer" else `{count} peers`, tone = "muted", size = "small" },
		ui.icon { "circle-help", tone = "muted", tooltip = LEGEND },
		ui.row { grow = true },
	}
	if props.private then
		table.insert(parts, ui.row {
			align = "center", gap = "small",
			ui.icon { "lock", tone = "muted" },
			ui.text { "Private: peers come from the tracker alone", tone = "muted", size = "small" },
		})
	elseif adding == nil then
		table.insert(parts, ui.button { "Add peers…", icon = "plus", small = true, variant = "ghost", msg = "peers-add", to = props.to })
	else
		local text = adding :: string
		table.insert(parts, ui.input {
			id = "riptide-add-peers",
			value = text,
			placeholder = "203.0.113.7:51413, [2001:db8::1]:6881",
			width = 300,
			mono = true,
			change = "peers-typed",
			to = props.to,
		})
		table.insert(parts, ui.button {
			"Connect",
			small = true,
			variant = "outline",
			disabled = text == "",
			msg = if text ~= "" then { add_peers = { hash = props.hash, peers = text } } else nil,
			to = if text ~= "" then PROVIDER else nil,
		})
		table.insert(parts, ui.button { "Cancel", small = true, variant = "ghost", msg = "peers-add-cancel", to = props.to })
	end
	return ui.row { class = "riptide-peers-header", align = "center", gap = "small", table.unpack(parts) }
end

return component {
	title = "Riptide Peers",
	category = "Riptide",
	icon = "users",
	description = "A torrent's connected peers with qBittorrent's flags, ban and add peers.",
	styles = {
		[".riptide-peers-header"] = { padding = { 6, 12 } },
	},
	example = {
		hash = "aa",
		peers = {
			{ id = "203.0.113.7:51413", address = "203.0.113.7:51413", client = "qBittorrent 5.1.0", flags = "DUIE", legend = "D  downloading from them", connection = "BT", encryption = "RC4", progress = 0.62, percent = "62%", relevance = "40%", down = "1.2 MiB/s", up = "220 KiB/s", downloaded = "48.0 MiB", uploaded = "6.1 MiB" },
			{ id = "198.51.100.4:6881", address = "198.51.100.4:6881", client = "Transmission 4.0", flags = "UXP", legend = "U  uploading to them", connection = "μTP", encryption = "—", progress = 0.1, percent = "10%", relevance = "0%", down = "0 B/s", up = "80 KiB/s", downloaded = "0 B", uploaded = "2.0 MiB" },
		},
	},

	build = function(props: Props)
		local rows: { any } = {}
		for index, peer in props.peers do
			local address = ui.row {
				context = { peer_menu = peer.id },
				align = "center",
				ui.text { peer.address, truncate = true },
			}
			table.insert(rows, {
				id = peer.id,
				address = if props.menu == peer.id then context_menu {
					open = true, dismiss = "peer-menu-close", context = "peer-menu-close",
					to = props.to,
					items = {
						{ id = "copy", label = "Copy address", icon = "copy", copy = peer.address, msg = "peer-menu-close" },
						"separator",
						{ id = "ban", label = "Ban peer…", icon = "ban", danger = true, msg = { peer_ban = peer.id } },
					},
					address,
				} else address,
				client = peer.client,
				flags = ui.text { peer.flags, tooltip = if peer.legend ~= "" then peer.legend else nil },
				connection = peer.connection,
				encryption = peer.encryption,
				progress = progress { value = peer.progress, detail = peer.percent, width = 80, height = 4 },
				relevance = peer.relevance,
				down = peer.down,
				up = peer.up,
				downloaded = peer.downloaded,
				uploaded = peer.uploaded,
			})
		end
		local asked = find(props.peers, props.ban)
		return ui.column {
			grow = true,
			gap = "none",
			header(props),
			-- Ban goes straight to the provider from the click.
			asked and banner {
				tone = "danger",
				icon = "ban",
				text = `Ban {asked.address}?`,
				detail = "Riptide refuses this address on every torrent from now on.",
				action = { label = "Ban", msg = { ban_peers = { asked.id } }, to = PROVIDER },
				dismiss = "peer-ban-cancel",
				to = props.to,
			} or nil,
			table_view {
				id = "riptide-peers",
				grow = true,
				sortable = false,
				columns = {
					{ key = "address", title = "Address" },
					{ key = "client", title = "Client", width = 150 },
					{ key = "flags", title = "Flags", width = 60 },
					{ key = "connection", title = "Via", width = 48, muted = true },
					{ key = "encryption", title = "Encryption", width = 80, muted = true },
					{ key = "progress", title = "Progress", width = 96 },
					{ key = "relevance", title = "Relevance", width = 72, align = "right", mono = true },
					{ key = "down", title = "Down", width = 84, align = "right", mono = true },
					{ key = "up", title = "Up", width = 84, align = "right", mono = true },
					{ key = "downloaded", title = "Received", width = 80, align = "right", mono = true, muted = true },
					{ key = "uploaded", title = "Sent", width = 76, align = "right", mono = true, muted = true },
				},
				rows = rows,
				empty = "No peers connected",
			},
		}
	end,
}
