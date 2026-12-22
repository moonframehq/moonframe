# V2 Track 9 · Reviewed label emphasis

The shared GPUI and Rune `--agent` bridge can offer a normal-to-semibold
label edit on an explicitly inspected action. This increment uses the
existing public v1 proposal and outcome shapes and `PatchReviewAdapter`.

## Host policy

Use a private disposable project under the canonical OS temporary folder
on macOS or Linux, with `MOONFRAME_AGENT_REVIEW_SOCKET` connected to the
trusted reviewer. The project must opt into this literal form exactly once
in an ordinary module with no additional instances or application input reads.

```luau
return ui.row {
    msg = "open",
    semantic = { action = "card.open", id = "heading" },
    ui.text { weight = "normal", "Heading" },
}
```

The picked stack must have exactly one direct text child and a unique
public action. Static stack ancestors are supported. Width-rule sites
continue through their existing review policy.

## Protocol

1. Inspect the control in the native window. Read `status.revision` and
   `picked`. A selected-row fallback cannot authorize a property edit.
2. The trusted reviewer sends
   `{"review":"grant_label_weight","revision":"<current revision>"}`.
   The host binds the exact loaded bytes, source identity and picked action.
3. Public `describe` advertises `edit_site.site = "label_weight"`,
   `field = "weight"` and the single `semibold` choice. Submit
   `propose_site` with the discovered owner, action, id, revision and
   `change = "semibold"`.
4. The worker replays the complete view in isolated VMs. It changes the
   expected old tree's one weight and requires equality with the candidate
   tree before creating inert views. The reviewer reads `{"review":"summary"}`
   and sends `{"review":"reject","token":N}` or
   `{"review":"approve","token":N}`. The shared confirmation shell can
   render the summary where the project provides `confirm` and `dialog`.
5. Poll `outcome` using the proposal and original revision. `written`
   only confirms publication. `loaded` additionally checks the source and
   current control's weight. Presentation remains unsupported.
6. Keep working. Inspect the same control again after the reload and any
   later input. Discover `propose_site_undo`, submit it with the new
   revision and target, and review its fresh token. The inverse replays
   against current state and restores the exact original bytes. Rejecting
   an undo keeps the inverse available for a retry.

The grant, source, passive trees and decision tokens stay on the host.
No public method accepts source, replacement expressions, paths or review
decisions. Only one weight grant and one previous weight receipt are held.
The first increment checks the built view. It does not establish pixel
presentation, native focus preservation or behavior of unseen future views.

## Headless regression targets

Run `cargo test --locked -p moonframe-providers --lib window_agent::review::`
and `cargo test --locked -p moonframe --lib launch::agent::`, then repeat
the latter for `moonframe-rune`. The shared fixture supplies a recorded
inspection observation, drives the actual bridge and workspace reload,
and exercises rejection, conflict, stale decisions, sibling changes,
publication, later input and reviewed undo.
