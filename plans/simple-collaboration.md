# Simple collaboration | Implementation plan

31 December 2026 · Moonframe base f4baaa6e2 · Sheprd dependency d378ca7 · Pi reference 0bf1039d21

## The product decision

Maya and Lee should be able to discuss a trip, edit its plan and ask an agent one question without sharing the owner's other work. Keep three decisions independent. Who can see a conversation? Who can change each document? Who can start an agent turn? A role in one room must never unlock another room, a local provider, files, shell, or a tool permission.

The original design in [simple-sharing.md](simple-sharing.md) is the destination. This plan separates what already works from changes that require a new Sheprd protocol. [Open the offline comparison](../docs/simple-collaboration.html).

### Available on main before this change

- A .simple copy is an independent, confined snapshot. A browser Live Link projects eligible new owner and agent text. Tools, private context and earlier turns stay out. Keep both formats working.
- Native document editing transfers current JSON and row IDs. The host keeps Loro history including deleted values. The structured editor APIs are ahead of their UI.
- A temporary note supports immediate draft edits, conflict recovery, presence and shared carets over individual encrypted Sheprd tunnels. Its host must be online. Native participants redeem one invitation each.

### Implemented in this worktree

- Group chat uses a separate link and authenticated greeting. Sessions reuse pinned relay discovery, Noise tunnels, the one-use grant lifecycle, private clipboard and bounded shutdown. A private relay setting is exclusive. A host can prefer Amsterdam or San Francisco for a new public room. An existing invitation is tied to the original listener.
- Up to eight participants, 12 hours, 2 KiB per message, 32 entries and 8 KiB of recent text. Joining reveals this retained history including questions. Older entries and pending decisions on them expire. No storage, attachments, executable UI or automatic history import.
- The host assigns IDs, roles and message sequence numbers. Guests begin with Chat. View reads, Chat adds human messages, Ask adds a request for the agent. Only the host changes roles, removes participants and forwards or declines an immutable request. Removing Ask cancels outstanding questions. A new grant starts over, even under the same name.
- The host reviews and forwards a single quoted question as a local prompt. A selected idle local chat with unchanged session, no active Live Link, no Auto, and no automatic tool approval mode is required. Automatic tool approvals are paused until the forwarded turn finishes. Submitted means accepted by the local queue, not that the model answered. Its wording is advisory. No guest can submit directly or answer tool approvals. The owner decides what reply to paste back. No room digest is appended.
- The note and room share one panel and one session slot. A group is not yet a persisted multi-author ACP transcript. Browser Live Links remain read-only.

## Delivery order

Start with 1. Develop 2 and 3 in parallel against agreed wire fixtures. Use both for 4. Develop 5 independently, then attach 6. Ship 7 once 2, 4 and 5 interoperate. Build 8 against the same contract. Defer 9 until revocation and storage semantics have been reviewed. Work on 10 independently. Apply 11 throughout.

### 1 · Qualify the native room

**Owners** Moonframe chat, Simple, relay operations. **Entry** Current group implementation.

1. Start two clean desktop profiles in separate VMs. Paste one-use invitations privately. Keep the real invitation, names and desktop notifications out of captures. Record join, role change, request, decline, forwarding, reply pasted by host, removal and quit.
2. Run the public group probe separately with each built-in endpoint using MOONFRAME_TEST_RELAY. Distinguish listener readiness from guest admission. On TooMany, record a redacted outcome, offer the other public region for a fresh room and investigate relay capacity. Never redirect an issued link or override a private pin.
3. Verify the panel at small window sizes, keyboard navigation, long names, multiline text, close/reopen, eight participants and 32 retained posts. Check refusal preserves an unsent draft. Add an unread counter and keep the reader's scroll position when reviewing an older question.
4. Add role selection before copying an invite. Default cold invitations to View when the host shares prior history. Show a history preview and a visible warning for automatic tool approval. Add withdrawal for unused invites and an expiry countdown.

**Exit** Both regional probes pass or operations declares a documented outage. Two real desktops agree on message order and removal. No private prompt, clipboard credential or draft appears in shared state, captures or logs. Disable only the group capability if rollout fails.

### 2 · Give guest questions their own ACP identity

**Owners** Sheprd chat protocol and ACP, then Moonframe chat. **Dependency** Coordinate a signed release and update Simple's pinned program together.

1. Define a negotiated guest request with room ID, grant ID, request ID, session epoch, unverified/verified author, question and optional quoted discussion. Carry request ID on the waiting permission, accept/deny, withdrawal, terminal result and transcript entry. Keep tool permissions a disjoint type.
2. Use a separate guest command connection. The pinned ACP treats guest submission as a guest connection. Never reuse the owner's command writer for it. Require advertised support before offering direct submission. Keep the manual owner-forward path explicitly labelled on older versions.
3. Maintain a host ledger with pending, approved, dispatched, declined, withdrawn and expired states. Serialize a decision against removal, deduplicate retries and recheck scope just before dispatch. Cancel work still waiting when a grant changes. Never promise to recall a turn already dispatched.
4. Replace manual forwarding with an ACP guest card. Default to one approval per request. Add “Always allow for this room” only for the current grant after a second confirmation. Show the actual tool mode and the risk of unverified names. A guest never answers tools, even when trusted to ask.

**Exit** Mixed-version clients fail closed. Two identical display names cannot share approvals. Replay, reconnect, demotion during approval and cancellation while busy are tested through real ACP connections. One accepted request produces exactly one attributed turn.

### 3 · Persist the people conversation and identity

**Owners** moonframe-sync, moonframe-chat, Simple. **Entry** Decide retention and the history boundary for each invitation.

1. Store accepted human messages in a per-room owner document with immutable message IDs, author grant ID and host sequence. Use Loro for replication, with authorization outside the document. Keep moderation and tool decisions host-only. Enforce an initial visible range before encoding a snapshot. Never transmit a raw owner replica that includes tombstones.
2. Place guest, owner, agent and human-only entries in the transcript. Add a people/agent destination switch and keyboard shortcut after checking existing bindings. Preserve unsent text per room. Offer a preview of the exact previous messages included with a prompt. Limit to 50 entries and 8 KiB, label omissions, remove unsent material from revoked grants, and only advance the digest after ACP acceptance.
3. Offer optional verified identity through a no-scope GitHub device flow, subject to provider approval. Verify locally, discard tokens and bind the verified account to a grant. Keep typed names visibly unverified. Request consent before exporting a Mac name or avatar, cap decoded dimensions, strip metadata and deliver through the tunnel.
4. Save locally under the owner's profile with configurable deletion. Provide clear-history and export controls. Expire peer caches at the share boundary. Keep transient carets, presence and invite secrets out of backups.

**Exit** Restart preserves agreed history and author attribution. A late join, empty history, truncation and a revoked grant reveal no excluded content. Human-only chat starts zero turns.

### 4 · Unify chat, response visibility and permissions

**Owners** moonframe-share, chat projection and Simple. **Dependencies** 2 and 3.

1. Introduce a versioned session manifest. Grants specify transcript ranges, human posting, prompting, permitted documents, actions, copy/export and expiry. Unknown capability bits deny access. New memberships cannot inherit an older generation's trust.
2. Associate assistant output with approved request IDs and send only allowed text through the existing privacy projection. Preserve safe attribution for Auto and guests, suppress scheduled/private turns, enforce SetShared acknowledgement and clear it on every end path. Preview before enabling automatic room replies.
3. Show pending, running, declined and failed states to the requester. Surface a host-only revoke control, confirmation outcome and “End for all”. Paginate roster and history separately. Bind all commands to the source window, generation and chat session.

**Exit** Agent replies for permitted turns appear once. Concurrent local and scheduled turns, user switches, failed notices and stale approvals leak nothing. Unsupported clients stay in their original mode.

### 5 · Share drawn windows and structured data

**Owners** moonframe-core, moonframe-sync, moonframe-share.

1. Add a read-only projection of allowed view nodes with stable IDs, revision, bounded styles and content hashes. Exclude callbacks, input secrets, code, local paths and private provider data. Start with immutable snapshots, then send deltas against an acknowledged base. Fall back to a fresh view on a gap.
2. Let the owner select explicit mod/document pairs. Connect the existing revision-checked set, insert, move and remove operations to native lists, checks and tables. Enforce 64 KiB operations, 2 MiB current values and depth 32 on every ingress. Keep deleted history on the host.
3. Apply optimistic changes in a local overlay keyed by operation ID. On acknowledgement remove the overlay and replay independent newer edits against the agreed view. Show conflicted drafts on overlapping edits. No blind retries of stale revisions.
4. Proxy map tiles through the owner using an allowlist, bounded cache and byte limits. Reject arbitrary URLs. Fetch only visible tiles and strip location metadata from unrelated screens.

**Exit** Two desktops edit a checklist, reorder rows and recover a conflict. A hidden document causes no redraw. A malicious window cannot obtain host or guest files, run code remotely, or direct an outbound request.

### 6 · Permit actions and undo

**Owners** view_access, native host, Simple. **Dependency** 5.

Build a per-view action catalogue from controls that address only the shared window. Require grant, view revision, control ID, action nonce and schema-checked value. Refuse provider, shell, other-mod, filesystem and process actions. Check again immediately before execution. Attribute the accepted change visibly. Keep a bounded inverse or pre-change snapshot and enable undo only for an authorized person while the affected revision still matches. Invalidate it on an intervening change.

**Exit** A stale click after a reorder cannot affect the new row. Simultaneous actions have deterministic order. A removed participant cannot execute queued work. Undo cannot erase another person's subsequent edit.

### 7 · Native join, reconnect and navigation

**Owners** desktop, Simple and relay client. **Dependencies** 2, 4 and 5.

Register a versioned simple:// handler. Validate schemes, sizes, expected room, relay pin and grant before rendering a consent screen. Never log the fragment. Show joined rooms in a separate sidebar section with host, role, history boundary, online state and expiry. Resume with a device-bound credential in OS secure storage, short backoff with jitter and a last-acknowledged cursor. Do not reuse the initial invitation. On revocation erase the credential, cancel outgoing drafts and show an ended state. Allow a confined copy only when explicitly granted.

**Exit** Exercise cold and warm starts, concurrent windows, network loss, process restart, account change, stale links and forced revocation. No duplicate posts or silent access after expiry. Keep paste-to-join as a fallback.

### 8 · Browser collaboration

**Owners** Sheprd share viewer and relay, Moonframe host. **Dependencies** 4–6.

Keep v0 readers isolated. Negotiate a writable protocol over the existing browser tunnel. Decode the same bounded projection in the WASM viewer and render inert DOM controls. No guest execution of agent Luau, HTML or arbitrary scripts. Start with human messages, then reviews and edits, then actions. Add “Open in Simple”. Enforce all permissions on the host even for custom clients. Test mobile Safari and desktop browsers, offline page, blocked assets, link handling and unsupported versions.

**Exit** Native and web agree on IDs, ordering, revision conflicts and revocation. Invalid frames terminate the offending connection only. Browser guests see unavailable when no live host can serve them.

### 9 · Work while the host is offline

**Owners** Sheprd relay and native sync. **Dependency** 7 and a separate storage and privacy review.

Specify consent, deletion, quota, retention, opaque room routing and metadata exposure before storing anything. Use reviewed encrypted storage primitives and membership epochs. Store only authorized human messages and document changes. Keep agent turns, tool approvals, window actions and privileged decisions online-only. Deduplicate per-device operations, replay from checkpoints and reconcile on the owner. Define revocation at an explicit epoch boundary. Reject old-epoch writes and rotate for future access. Acknowledge that already downloaded content cannot be recalled.

**Exit** Partition, reconnect, expired quota, corrupt updates, replay, simultaneous edits and revoked offline clients converge or fail visibly. Show the last host contact time. Always-on remote agents require a separate sign-in and custody design.

### 10 · Finish copy and fallback paths

**Owners** desktop and received-window runtime. Independent of relay delivery.

Audit file association, drag/drop, picture inclusion and “Continue with my agent” against the current .simple reader. Add missing entry points through one validated importer. Cap archive expansion, check media types, preview disclosure, isolate received code, and make continuation a deliberate local copy with no inherited permissions. Keep export-for-debugging a different action.

**Exit** A trip shared across two clean machines keeps the intended stops and pictures. A malformed archive or an agent-written window requesting unrelated capabilities is refused.

### 11 · Release gates for every phase

- Run the focused share, provider and Simple shell tests, strict Luau types, Rust formatting, Clippy, size and sorting checks. Keep opt-in live probes separate from deterministic local relay tests.
- Test eight participants, a slow reader, churn, duplicate names, stale generations, dropped clipboard callbacks, setup timeout, mid-edit revocation and shutdown. Run a synthetic two-region probe without personal data. Never include invitation materials in a report.
- Compare builds back to back on identical hardware. Measure input-to-paint, p95 and p99 frame times, bytes per action, worker memory and idle wakeups for a trip map, chart and 1,000-row table. Target 8.33 ms per frame at 120 Hz, no idle rendering and no sharing workers when unused. Coalesce bursts off the UI thread.
- Release behind negotiated capabilities. Disable each new capability independently. Roll back to read-only viewing or an explicitly labelled manual flow. Never silently elevate an unsupported action to a local command.

## Reproduce the current checks

```sh
cargo test --locked -p moonframe-core -p moonframe-chat -p moonframe-share --features moonframe-share/editing --lib -- simple_copies share:: editing::
just types apps/simple
cargo clippy --locked -p moonframe-share -p moonframe-chat -p moonframe-core --all-targets --all-features -- -D warnings
MOONFRAME_TEST_RELAY=https://ams3.relay.sheprd.org cargo test --locked -p moonframe-share --features editing --lib public_group_chat -- --ignored
MOONFRAME_TEST_RELAY=https://sfo3.relay.sheprd.org cargo test --locked -p moonframe-share --features editing --lib public_group_chat -- --ignored
```
