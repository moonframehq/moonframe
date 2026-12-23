-- The places of Earlier Chats, on its left: Recent, Favorites, the user's
-- folders, what others sent, and Examples at the bottom. A chat dragged onto
-- a folder moves there.

local icon_button = use "icon-button"
local menu = use "menu"

type Naming = { id: any, value: string, chat: string? }
type Props = {
	place: any,
	unread: number?,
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
	description = "Recent, Favorites, folders and Examples, beside the chats they hold.",
	when = "Simple's `chat-history` only: it hears `{ go = place }`, `{ onto = place, phase, carry }`, `new-folder`, `{ folder_menu = id }`, `{ pick = id }` and what is typed as a folder's name.",
	props = {
		["place"] = "the place shown: `recent`, `favorites`, `received`, `examples` or a folder's id",
		["unread"] = "how many of the user's chats are unread",
		["folders"] = "{ id, name, unread }",
		["received"] = "someone sent the user a chat",
		["examples"] = "`app.chat.examples`; no place for them while they are hidden",
		["over"] = "the place a chat is held over",
		["menu"] = "the folder whose menu is open",
		["naming"] = "the folder being named, { id?, value }: a new one without its id",
	},
	styles = {
		[".rail"] = { padding = { 6, 8, 12, 8 }, gap = 2 },
		[".rail-place"] = { padding = { 0, 8 }, radius = 7, gap = 8 },
		[".rail-place:hover"] = { background = "list-hover" },
		[".rail-place:selected"] = { background = "secondary" },
		[".rail-place:over"] = { background = "accent/20" },
		[".rail-heading"] = { padding = { 0, 4, 0, 8 } },
		[".rail-dot"] = { background = "accent", radius = 4 },
		[".rail-name"] = { background = "card", border = "all", border_color = "accent", radius = 7, padding = { 4, 8 } },
		[".rail-more"] = { opacity = 0 },
		[".rail-place:hover .rail-more"] = { opacity = 1 },
		[".rail-place:hover .rail-count"] = { opacity = 0 },
	},
	example = { place = "recent", unread = 2, folders = { { id = "home", name = "Home", unread = 0 }, { id = "work", name = "Work", unread = 1 } }, examples = { hidden = false, unread = 6 } },

	build = function(props: Props)
		local function place(id: any, icon: string, name: string, mark: any, folder: boolean?): Element
			local here, over = props.place == id, props.over == id
			local open = folder == true and props.menu == id
			local more = folder and icon_button { icon = "ellipsis", size = "small", tooltip = "More", active = open, msg = if open then "close-menu" else { folder_menu = id } }
			return ui.row {
				key = `place-{(string.gsub(tostring(id), "[^%w_-]", "-"))}`,
				class = "rail-place",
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
					then ui.row { class = if folder then "rail-count" else nil, hug = true, ui.text { tostring(mark), size = "small", tone = if here then "accent" else "muted" } }
					elseif mark == true then ui.row { class = "rail-dot", width = 8, height = 8, shrink = false }
					else nil,
				folder and ui.row {
					class = if open then nil else "rail-more",
					float = { top = 2, right = 2 },
					if open
						then ui.popover {
							open = true,
							dismiss = "close-menu",
							side = "bottom",
							align = "start",
							gap = 4,
							width = 170,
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
				class = "rail-name",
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
			class = "rail",
			grow = true,
			ui.column {
				grow = true,
				scroll = true,
				style = { gap = 2 },
				place("recent", "clock", "Recent", props.unread),
				place("favorites", "star", "Favorites"),
				props.received and place("received", "inbox", "Received"),
				#folders > 0 and ui.row {
					class = "rail-heading",
					height = 32,
					shrink = false,
					align = "center",
					ui.text { "Folders", size = "small", tone = "muted" },
					ui.spacer(),
					icon_button { icon = "plus", size = "small", tooltip = "New folder", msg = "new-folder" },
				},
				table.unpack(folders),
			},
			examples and not examples.hidden and place("examples", "sparkles", "Examples", if props.place == "examples" then examples.unread else (examples.unread or 0) > 0),
		}
	end,
}
