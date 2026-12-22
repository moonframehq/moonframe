# Review a live Files layout

Run one of these from the repository root, first for Rune or second for GPUI.

```sh
cargo run --locked -p moonframe-rune --example live_explorer -- --no-user
cargo run --locked -p moonframe --no-default-features --features markdown,alacritty,docs,messaging,studio --example live_explorer -- --no-user
```

Each launch mounts the shipped Luau Explorer over sample files in a
disposable project. Changes affect the shared Files rule in that project
and last until the window closes. The default session has no external client.

1. At 239 pt, select `main.rs` and click **Explain only**. The file has a
   size, but the rule hides it below 240 pt. This stays local and retires
   any previous offer. Click **Inspect selection** to try 220 pt.
2. Compare 210, 239 and 280 pt. Only the middle row gains **12 KB**.
   Long filenames may lose space. **Reject** leaves the source unchanged.
3. Inspect again, choose a minimum and click **Apply layout**.
   Open `docs` and `tests`, then select `docs/notes.txt`.
4. Click **Undo layout**, review the inverse and click **Restore layout**.
   The sizes disappear again. Both folders and the later selection stay.
   Keep the original row in the visible tree so it can be checked again.
5. Inspect `pending.txt` (missing size) and `main.rs` at 280 pt (already
   visible). Neither case needs a lower minimum.

## Connect a suggestion process

Set `MOONFRAME_EXPLORER_STDIO=1` when launching and pipe the child's
stdout and stdin separately. When there is an available edit,
**Ask for a change** sends the typed
question, request number, public layout facts, allowed minimums and
instructions in one JSON line. The question is shared verbatim, so keep
private information out of it. The host omits file names, source, provider
data and approval tickets. There is no built-in model.

Reply on stdin with the matching request and one offered number, for
example `{"request":1,"minimum":232}`, or use `null` for no suggestion.
Declining leaves the original explanation visible. The host uses the
selected command to determine whether to ask for a change. Interpreting
the free text is the client's job.
End with a newline and stay within 1024 bytes including that newline.
The client can suggest a preview. The window owns rejection, approval
and undo. A stale selection or changed source invalidates approval.

## Connect an unfamiliar agent (`WindowAgent` v1 protocol)

Set `MOONFRAME_EXPLORER_AGENT=1` (and optionally `MOONFRAME_EXPLORER_GOAL=...`)
when launching either the Rune or GPUI binary to speak the full public
NDJSON `WindowAgent` v1 protocol over stdin/stdout without host pre-filtering:

- Discovery & read-only inspection: `describe`, `status`, `picked`, `query`, `explain`
  (works on hidden values at 239 pt, already-visible values at 280 pt, and missing
  values such as `pending.txt`).
- Read-only explanation reply: `publish_explanation` displays an agent note in the
  window with zero proposals created.
- Proposals & verification: `propose_site`, `propose_site_undo`, and `outcome`
  (tracks `queued` -> `denied` / `written` -> `loaded` with a new `loaded_revision`,
  which the agent re-verifies via `query` + `explain` on the same connection).

See `scripts/explorer/agent-trial/run_trial.py` and `plans/v2-track2-agent-trial.md`
for the automated negative-control suite and live interactive / LLM steering guide.

```mermaid
flowchart TD
    A[Selected Files row] --> B{Size present but hidden?}
    B -->|No| C[Explain without editing]
    B -->|Yes| D[Local choice or external suggestion]
    D --> E[Replay both Luau versions at three widths]
    E --> F{Review in the window}
    F -->|Reject| G[Discard preview]
    F -->|Apply| H[Recheck and write the temporary source]
    H --> I[Reload and continue working]
    I --> J[Review inverse against current state]
    J --> K[Restore the rule and keep later work]
```

The shell supplies the pane width as a prop. Inspection reads the selected
semantic row in the mounted tree. The comparisons show passive projections
of replayed rows. This example does not measure the physical pane, pick
arbitrary pixels or offer general source editing. It holds one undo.

Run each launch command with `--check` appended for a load check. For the
review tests replace `cargo run` with `cargo test` and remove `-- --no-user`.
For a GPUI window with GPU capture support, run the following separately.

```sh
cargo test --locked -p moonframe --no-default-features --features markdown,alacritty,docs,messaging,studio,capture --lib -- studio_window::live_files_review --ignored --nocapture --test-threads=1
```
