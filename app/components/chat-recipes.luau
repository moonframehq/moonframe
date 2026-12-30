-- Called on Send, never while typing or drawing a conversation. Only text
-- from the bundled catalogue goes in the brief. The prompt stays separate.
local recipes: any = use "app-recipes"
local templates: any = use "recipe-templates"

type Props = { brief: string?, prompt: string, shows: boolean? }

return component {
	title = "Chat Recipes",
	category = "Data",
	icon = "layout-template",
	description = "Suggests app layouts to the agent for the first prompt in a local chat.",
	when = "Inside agent-chat when an app can build its own windows.",
	props = {
		["brief"] = "the first prompt's instructions",
		["prompt"] = "the words being sent",
	},
	example = { shows = true, prompt = "Build a sales pipeline" },

	build = function(props: Props): any
		if props.shows then
			return ui.text { "Find a layout for a new app", tone = "muted" }
		end
		local prompt = props.prompt
		if not props.brief or not string.find(prompt, "%S") or string.match(prompt, "^%s*[/!]") then
			return props.brief
		end
		local matches = recipes { query = string.sub(prompt, 1, 1024), limit = 2 }
		if #matches == 0 then
			return props.brief
		end
		local lines = {
			props.brief,
			"",
			"# Related app layouts",
			"If they want a window, read the closest matching template in Simple's templates folder and adapt it in their window. Leave the template unchanged. Label sample data. Check live access separately.",
		}
		local plugins: { string } = {}
		for _, match in matches do
			local file = templates { id = match.id }
			local title = if file then `{match.title} ({file})` else match.title
			table.insert(lines, `- {title}. {match.description} Components to consider: {table.concat(match.components, ", ")}.`)
			if match.plugin then
				local id = `bundled/{match.plugin}`
				if not table.find(plugins, id) then table.insert(plugins, id) end
			end
		end
		if matches[1].start then
			table.insert(lines, "Starting this window: " .. matches[1].start)
		end
		if #plugins > 0 then
			table.insert(lines, `Optional tools: {table.concat(plugins, ", ")}. Only for a requested capability, check app:plugins first. Use the listed ID and respect refusals. Keep private data and actions in the plugin.`)
		end
		return table.concat(lines, "\n")
	end,
}
