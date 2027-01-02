-- The account questions, with the chat that asks named.

local simple_accounts = use "simple-accounts"

type Props = { accounts: any, chats: { any }, live: { any } }

-- Each chat's title by its window's mod. The shell draws as a chat streams,
-- so it is one pass, and none unless a question shows.
local function parties(props: Props): { [string]: string }
	local titles: { [string]: string } = {}
	local accounts = props.accounts
	if #accounts.asks == 0 then
		return titles
	end
	for _, chat in props.chats do
		titles[`window-{chat.window}`] = chat.title or "New chat"
	end
	for _, chat in props.live do
		local party = string.match(chat.cwd or "", "window%-%d+$")
		if party and chat.owner == "shell" then
			titles[party] = chat.name or (chat.view and chat.view.title) or titles[party] or "New chat"
		end
	end
	return titles
end

return component {
	title = "Account Asks",
	category = "Simple",
	icon = "key-round",
	description = "Simple's account questions, naming the chat that asks.",
	when = "Simple's shell only.",
	props = {
		["accounts"] = "the shell's `app.accounts`",
		["chats"] = "the shell's own list of chats",
		["live"] = "the records in `app.chat.chats`",
	},
	example = {
		accounts = { services = {}, asks = {}, grants = {}, denied = {} },
		chats = {},
		live = {},
	},

	build = function(props: Props)
		return simple_accounts { id = "accounts", accounts = props.accounts, chats = parties(props) }
	end,
}
