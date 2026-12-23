-- The accounts button, with the chats named: who asks for an account, and
-- who may use one.

local simple_accounts = use "simple-accounts"

type Props = { accounts: any, chats: { any }, live: { any }, open: boolean? }

-- Each chat's title by its window's mod. The shell draws as a chat streams,
-- so it is one pass, and none unless they show: in a question, or in the
-- open panel.
local function parties(props: Props): { [string]: string }
	local titles: { [string]: string } = {}
	local accounts = props.accounts
	if #accounts.asks == 0 and not (props.open and #accounts.grants + #accounts.denied > 0) then
		return titles
	end
	for _, chat in props.chats do
		titles[`window-{chat.window}`] = chat.title or "New chat"
	end
	for _, chat in props.live do
		local party = string.match(chat.cwd or "", "window%-%d+$")
		if party and chat.owner == "shell" then
			titles[party] = (chat.view and chat.view.title) or titles[party] or "New chat"
		end
	end
	return titles
end

return component {
	title = "Account Asks",
	category = "Simple",
	icon = "key-round",
	description = "Simple's accounts button, its questions naming the chat that asks.",
	when = "Simple's shell only.",
	props = {
		["accounts"] = "the shell's `app.accounts`",
		["chats"] = "the shell's own list of chats",
		["live"] = "the records in `app.chat.chats`",
		["open"] = "the panel shows",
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
