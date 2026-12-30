-- A generated window only chooses which repo to show. The guarded mod owns
-- the controls, draft and private replies. Give different paths distinct
-- instances even when a window reuses its id.
type Props = { id: string, path: string }

local function instance(id: string, path: string): string
	local key = `{#id}:{id}{path}`
	local a, b = 5381, 52711
	for i = 1, #key do
		local byte = string.byte(key, i)
		a = bit32.band(a * 33 + byte, 0xffffffff)
		b = bit32.band(bit32.bxor(b * 31, byte), 0xffffffff)
	end
	return string.format("git-%08x%08x", a, b)
end

return component {
	title = "Git Workspace",
	category = "Simple",
	icon = "git-branch",
	description = "Review changes and local branch history, stage files, commit the index, pull and push with confirmation.",
	when = "The user wants to review or commit changes in a Git repository known to the projects provider.",
	props = {
		["id"] = "a stable id for this pane",
		["path"] = "absolute repository root in a project folder",
	},
	example = { id = "review", path = "/code/sample" },

	build = function(props: Props)
		local path = string.gsub(props.path, "/+$", "")
		return ui.mount {
			"git-workspace",
			id = instance(props.id, path),
			props = { path = path },
		}
	end,
}
