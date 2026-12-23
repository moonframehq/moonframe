# Track 16 · Visual property inspector

The trusted reviewer is a separate Moonframe window. Its process provider
owns the private review connection. Only explicit clicks request work.
Neither the inspected app nor the public agent receives the decision token.

![Inspector preview of a padding change](screenshots/v2-track16-inspector.png)

The GPUI capture uses the real inspector view with a synthetic review.

## Try it

Use a current unsealed GPUI or Rune build of `moonframe-app` on macOS or
Linux, with Python 3. Run from the repository root. Set `bin` to the binary
built from this tree. Use fresh directories for each run.

```sh
bin="${CARGO_TARGET_DIR:-target}/debug/moonframe"
project=$(python3 -c 'import tempfile, pathlib; print(pathlib.Path(tempfile.mkdtemp()).resolve())')
sockets=$(mktemp -d /tmp/mf16.XXXXXXXX)
cp -R examples/property-inspector/demo "$project/app"
INSPECTOR_SOCKET="$sockets/review" "$bin" --no-user examples/property-inspector &
# Wait for Ready in the inspector before starting the second process.
MOONFRAME_AGENT_REVIEW_SOCKET="$sockets/review" "$bin" --no-user --agent-socket "$sockets/agent" "$project/app"
```

1. Click **Pick a control**, then **Field notes**. On GPUI leave the pick
   card open. In the inspector click **Read selection**. The measured hit
   can be a child of the action whose explicit properties appear below.
2. Choose **Normal → Semibold**. Compare the checked sample, reject,
   then repeat and approve. Only the disposable card module changes.
3. After reload, dismiss the old pick if needed, pick again and read.
   Check for **loaded**. Approve **Small → Large** padding the same way.
4. Type a draft. Pick again and undo weight first. Padding and draft stay.
   Rejecting an undo allows another try. Undo padding to recover the
   original bytes. Picking the input gives a read-only measurement.

## API and boundaries

On the existing trusted reviewer socket, `{"review":"properties"}` reads
the current generation, revision, public identity, measurements, explicit
values and available choices. Submit one choice with
`{"review":"preview_property","generation":N,"revision":"…","property":"padding","undo":false}`.
The host binds the current pick and pinned source, runs PatchReviewAdapter
off-thread replay, compares the entire tree after one typed substitution
and returns a checked style sample plus a token. Use the existing
`approve` or `reject` with that token. Read again to distinguish written
from verified reload. The Track 9 grant and v1 agent API are unchanged.

Only a unique public action on a static stack with one direct text child
in a single-consumer module without extra app reads is eligible. See the
demo for exact literal formatting. Padding must come first. Each anchor
must be unique and reversible. Width decisions retain their existing
policy. Missing or unsupported targets stay read-only. The sample uses
neutral text and the reviewer's theme. It makes no pixel presentation
claim. History covers one control per session and requires the last
verified bytes. External edits require a fresh review, with no automatic
rebase. No background polling or renderer hot-path instrumentation.

## Track 17 seam

For a future separately authorized personal save, bind the stable app ID
from trusted profile configuration, capture owner and SemanticAction
(action, id) from the current pick. Map `InspectorEdit` to Track 17's
`Change { key: Key { owner, target, property }, expected, desired }`.

| Property | Expected | Desired |
| --- | --- | --- |
| LabelWeight | Weight(Normal) | Weight(Semibold) |
| Padding | Padding(Small) | Padding(Large) |

Recheck the underlying baseline and identity at approval. A reviewed
reset selects just that key. No path, source, expression, row index or
review token belongs in the change. This track only publishes reviewed
source edits. Personal storage and provider routing remain independent.
