-- The places of Earlier Chats, on its left: Recent, Favorites, Saved UIs,
-- the user's folders, what others sent, and at the bottom Examples and a
-- way to Settings. A chat dragged onto
-- a folder moves there.

local icon_button = use "icon-button"
local menu = use "menu"

type Naming = { id: any, value: string, chat: string? }
type Props = {
	place: any,
	unread: number?,
	saved: number?,
	folders: { any },
	received: boolean?,
	examples: any,
	over: any,
	menu: any,
	naming: Naming?,
}

return component {
	title = "History Rail",
	category = "Simple",
	icon = "folder",
	description = "Recent, Favorites, Saved UIs, folders and Examples, beside what they hold.",
	when = "Simple's `chat-history` only: it hears `{ go = place }`, `{ onto = place, phase, carry }`, `new-folder`, `settings`, `{ folder_menu = id }`, `{ pick = id }` and what is typed as a folder's name.",
	props = {
		["place"] = "the place shown: `recent`, `favorites`, `saved`, `received`, `examples` or a folder's id",
		["unread"] = "how many of the user's chats are unread",
		["saved"] = "how many saved UIs there are",
		["folders"] = "{ id, name, unread }",
		["received"] = "someone sent the user a chat",
		["examples"] = "`app.chat.examples`; no place for them while they are hidden",
		["over"] = "the place a chat is held over",
		["menu"] = "the folder whose menu is open",
		["naming"] = "the folder being named, { id?, value }: a new one without its id",
	},
	styles = {
		[".history-menu"] = { padding = 4, radius = 10 },
		[".places"] = { padding = { 6, 8, 12, 8 }, gap = 2 },
		[".place-row"] = { padding = { 0, 8 }, radius = 7, gap = 8 },
		[".place-row:hover"] = { background = "list-hover" },
		[".place-row:selected"] = { background = "secondary" },
		[".place-row:over"] = { background = "accent/20" },
		[".place-heading"] = { padding = { 0, 4, 0, 8 } },
		[".place-dot"] = { background = "accent", radius = 4 },
		[".place-name"] = { background = "card", border = "all", border_color = "accent", radius = 7, padding = { 4, 8 } },
		[".place-more"] = { opacity = 0 },
		[".place-row:hover .place-more"] = { opacity = 1 },
		[".place-row:hover .place-count"] = { opacity = 0 },
	},
	example = { place = "recent", unread = 2, saved = 3, folders = { { id = "home", name = "Home", unread = 0 }, { id = "work", name = "Work", unread = 1 } }, examples = { hidden = false, unread = 6 } },

	build = function(props: Props)
		local function place(id: any, icon: string, name: string, mark: any, folder: boolean?): Element
			local here, over = props.place == id, props.over == id
			local open = folder == true and props.menu == id
			local more = folder and icon_button { icon = "ellipsis", size = "small", tooltip = "More", active = open, msg = if open then "close-menu" else { folder_menu = id } }
			return ui.row {
				key = `place-{(string.gsub(tostring(id), "[^%w_-]", "-"))}`,
				class = "place-row",
				state = if over then "over" else nil,
				height = 30,
				shrink = false,
				align = "center",
				selected = here,
				msg = { go = id },
				context = if folder then { folder_menu = id } else nil,
				accept = if folder or id == "favorites" then { onto = id } else nil,
				ui.icon { name = icon :: any, size = "small", tone = if here or over then "accent" else "muted" },
				ui.text { name, truncate = true },
				ui.spacer(),
				if type(mark) == "number" and mark > 0
					then ui.row { class = if folder then "place-count" else nil, hug = true, ui.text { tostring(mark), size = "small", tone = if here and id ~= "saved" then "accent" else "muted" } }
					elseif mark == true then ui.row { class = "place-dot", width = 8, height = 8, shrink = false }
					else nil,
				folder and ui.row {
					class = if open then nil else "place-more",
					float = { top = 2, right = 2 },
					if open
						then ui.popover {
							open = true,
							dismiss = "close-menu",
							side = "bottom",
							align = "start",
							gap = 4,
							width = 170,
							class = "history-menu",
							content = menu { items = {
								{ id = "rename-folder", label = "Rename…", icon = "pencil" },
								"separator" :: any,
								{ id = "delete-folder", label = "Delete Folder", icon = "trash-2", danger = true },
							} },
							more,
						}
						else more,
				},
			}
		end
		local naming = props.naming
		local function field(value: string): Element
			return ui.input {
				id = "folder-name",
				class = "place-name",
				value = value,
				placeholder = "Folder name",
				focus = true,
				change = "naming",
				submit = "named",
				blur = "named",
				keys = { escape = "not-named" },
			}
		end
		local folders: { any } = {}
		for _, folder in props.folders do
			table.insert(folders, if naming and naming.id == folder.id then field(naming.value) else place(folder.id, "folder", folder.name, folder.unread, true))
		end
		if naming and naming.id == nil then
			table.insert(folders, field(naming.value))
		end
		local examples = props.examples
		return ui.column {
			class = "places",
			grow = true,
			ui.column {
				grow = true,
				scroll = true,
				style = { gap = 2 },
				place("recent", "clock", "Recent", props.unread),
				place("favorites", "star", "Favorites"),
				place("saved", "bookmark", "Saved UIs", props.saved),
				props.received and place("received", "inbox", "Received"),
				if #folders > 0
					then ui.row {
						class = "place-heading",
						height = 32,
						shrink = false,
						align = "center",
						ui.text { "Folders", size = "small", tone = "muted" },
						ui.spacer(),
						icon_button { icon = "plus", size = "small", tooltip = "New folder", msg = "new-folder" },
					}
					-- No heading over nothing, but a way to the first one.
					else ui.row {
						class = "place-row",
						height = 30,
						shrink = false,
						align = "center",
						msg = "new-folder",
						ui.icon { name = "folder-plus", size = "small", tone = "muted" },
						ui.text { "New folder", tone = "muted" },
					},
				table.unpack(folders),
			},
			ui.row {
				shrink = false,
				align = "center",
				gap = "small",
				ui.column { grow = true, gap = "none", examples and not examples.hidden and place("examples", "sparkles", "Examples", if props.place == "examples" then examples.unread else (examples.unread or 0) > 0) },
				icon_button { icon = "settings", size = "small", tooltip = "How long chats are kept", msg = "settings" },
			},
		}
	end,
}
