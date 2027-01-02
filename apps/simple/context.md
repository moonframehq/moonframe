# Inspect chat context

Click the token count beside the chat controls. If the agent hasn’t reported usage, click **Context** instead. The top meter uses the agent’s latest figures. It shows remaining tokens only when the agent supplies a limit.

Expand **Instructions**, **History** or **Tool activity** to see what takes up space in the loaded transcript. Refresh after a turn to update the snapshot. The small bars compare these estimates with each other.

Simple counts roughly one token per four UTF-8 bytes across the most recent 4,096 loaded entries. The model may have summarized or dropped messages. Hidden system instructions, tool definitions, attachment contents and image tokens are unavailable. The estimates can differ from the reported total.

The chat provider returns counts privately to the requesting chat. Opening the inspector sends nothing to the agent and exposes no message text, tool output or instructions to generated windows.

**Compact now** sends `/compact` only when a live, writable session advertises the command and is idle. Your draft and attachments stay in place. The agent decides what to summarize and when to report updated usage.
