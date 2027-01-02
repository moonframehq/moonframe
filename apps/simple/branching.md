# Conversation branching

In a local Simple window chat, hover over one of your sent messages and choose **Fork from this message**. Select **Open fork** to copy the earlier conversation and the window version and saved inputs from just before that message. The message opens as an editable draft. Reattach any files and send when ready. The original stays unchanged.

To copy an entire idle chat with its current window and saved inputs, open the chat title menu and choose **Duplicate Chat…**. Both actions create a separate window folder with its own version history and no link to a saved UI. The window files include `APP.md` when present. External files, accounts and services remain shared.

Simple keeps recent prompt snapshots alongside window versions. Older messages, queued turns and messages sent while a snapshot was unavailable may have no matching version. **Fork text only** then opens an empty window with the earlier text and your draft. A first message sent before the window existed also starts with an empty window.

The ACP connection cannot rewind or clone sent history. Simple copies visible conversation text locally and gives a fresh agent session up to 16 KiB of recent text as background on the first ordinary prompt. Tool calls, hidden instructions and attachment contents are excluded. While a prompt is still queued, the pencil appears when the agent service supplies an edit token. **Save edit** keeps its position and attachments. A changed or already delivered prompt cannot be overwritten.
