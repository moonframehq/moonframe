# Agent Inbox

Open the inbox icon in Simple's header. A dot means something still needs
attention. Opening the panel leaves alerts unread. Click an alert with a
chevron to open the chat that sent it and mark just that alert read. This
works on read alerts too, without restarting the agent. **Mark read** and
**Mark all read** leave you in your current chat. **Clear read** removes
read alerts. Simple saves the list locally. At 50
alerts the oldest read one makes room. If all are unread, the inbox refuses
new alerts until you mark some read.

New alerts show the local date and time they arrived. Simple records the
calling chat's current agent, so an alert from Codex still says Codex after
you switch that chat to Claude Code. An unidentified sender shows as **Agent**.
Older alerts keep the details they had when saved. Plugin events and alerts
without a known chat have no link. Deleting a chat leaves its alerts in the
inbox and removes their links, including when history retention deletes old
chats. If a chat fails to open, the alert stays unread and you stay in your
current chat.

The plugin starts on. You can unpin it in the header menu or turn it off in
**Plugins…**. New local chats get one tool, `notify`, with `title` and `body`.
It can post an alert but cannot read or clear the inbox. Normal tool approval
applies. No chat history access, network access or desktop notifications are
needed.

A plugin can [post an event](../../../apps/simple/providers/agent_skill/simple-plugins/reference/luau.md#inbox-alerts)
on `simple/inbox`. These alerts are labelled **Plugin** because any mod can
publish there. The last 50 accepted event IDs are remembered, even after
clearing. Topics have no receipt and are shared, so keep sensitive data out
of them. See [reset-watch](../../../apps/simple/providers/agent_skill/simple-plugins/reference/reset-watch/main.luau)
for a working example.
