-- What a chat is, as a form: its name, its folder and whether it is a
-- favorite. `ui-bookmark` draws it under the chat's title and keeps its state.

local checkbox = use "checkbox"
local dropdown = use "dropdown"

type Folder = { id: string, name: string }

type Props = {
	name: string,
	-- What of the name is selected as the form shows, in bytes.
	select: { number }?,
	named: boolean?,
	favorite: boolean?,
	folders: { Folder }?,
	folder: string?,
	picking: boolean?,
	filing: string?,
}

local LABEL = 56

local function labelled(label: string, control: Element): Element
	return ui.row {
		align = "center",
		shrink = false,
		style = { gap = 10 },
		ui.row { width = LABEL, shrink = false, justify = "end", ui.text { label, size = "small", tone = "muted" } },
		control,
	}
end

local function folder(props: Props): Element
	if props.filing then
		return ui.input {
			id = "new-folder",
			class = "chat-form-field",
			focus = true,
			grow = true,
			value = props.filing,
			placeholder = "Folder name",
			change = "filing",
			submit = "file",
		}
	end
	local options: { any } = { { id = "none", label = "No Folder" } }
	for _, each in props.folders or {} do
		table.insert(options, { id = each.id, label = each.name, icon = "folder" })
	end
	table.insert(options, "separator")
	table.insert(options, { id = "new", label = "New Folder…", icon = "folder-plus" })
	return dropdown {
		icon = "folder",
		options = options,
		selected = props.folder or "none",
		open = props.picking,
		toggle = "folders",
		dismiss = "folders",
		chevron = "chevrons-up-down",
		trigger_width = 240,
		width = 240,
		max_height = 260,
	}
end

return component {
	title = "Chat Form",
	category = "Simple",
	icon = "square-pen",
	description = "A chat's name, its folder and whether it is a favorite, to change.",
	when = "Simple's `ui-bookmark` only: it hears `called`, `rename`, `cancel`, `folders`, `{ pick = id }`, `filing`, `file` and `star`, and takes Escape for `not-filed` while there is a folder to name.",
	props = {
		["name"] = "what is typed as its name",
		["select"] = "what of it is selected as it shows, { start, end } in bytes",
		["named"] = "the user gave it that name: without one it has its agent's",
		["favorite"] = "whether it is one; nil when it can't be yet",
		["folders"] = "`app.chat.history.folders`; nil without a history",
		["folder"] = "the id of the one it is in",
		["picking"] = "the list of folders is open",
		["filing"] = "the name typed for a new folder, while there is one",
	},
	styles = {
		[".chat-form-field"] = { background = "background", border = "all", border_color = "border", radius = 7, padding = { 5, 8 } },
	},
	example = { name = "Half marathon", favorite = true, folders = { { id = "folder-1", name = "Running" } }, folder = "folder-1" },

	build = function(props: Props)
		return ui.column {
			shrink = false,
			style = { gap = 10 },
			labelled("Name", ui.input {
				id = "called",
				class = "chat-form-field",
				focus = props.filing == nil,
				grow = true,
				value = props.name,
				caret = props.select :: any,
				placeholder = if props.named then "Empty for the agent's title" else "Name",
				change = "called",
				submit = "rename",
				keys = { escape = "cancel" },
			}),
			props.folders and labelled("Folder", folder(props)),
			props.favorite ~= nil and labelled("Favorite", checkbox { label = "Offer it over each new chat", checked = props.favorite, msg = "star" }),
		}
	end,
}
