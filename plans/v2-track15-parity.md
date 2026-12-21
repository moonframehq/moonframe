# Track 15 · Cross-host reviewed Explorer regression

Run from the repository root on macOS or Linux.

```sh
python3 -B scripts/explorer/host-parity/run.py --json /tmp/moonframe-host-parity.json
python3 -B -m unittest discover -s scripts/explorer/host-parity
```

The runner builds the existing GPUI and Rune headless test targets with
Each host runs four independent sessions. Each session uses the same live
Explorer mount for both pane allocations and all four checkpoints.

| Dimension | Cases |
| --- | --- |
| Renderer | GPUI test window, Rune headless runtime |
| Pane allocation | 239 pt, 320 pt |
| Appearance | Light, dark |
| Fluent locale | en-US, fr |
| Checkpoint | Before, applied, later work, selectively undone |

## What gets exercised

The disposable project uses the shipped Explorer, file icon and stylesheet.
It replaces the filter placeholder with a Fluent lookup in the temporary
copy and supplies English and French resources. The shell also renders a
translated heading. No personal filesystem listing or app profile is used.

The authorized edit changes `SIZE_MIN_WIDTH` from 240 to 232. The host
reviews and approves it at 239 pt through the existing threshold controller,
isolated worker and rendered `confirm.luau` dialog. Both widths are included
in the reviewed comparison. The 320 pt allocation is a live positive
control where the size must remain present throughout.

Each publication uses the existing approved-write and source-watcher paths.
The controller must attest the loaded revision. The test checks exact
source bytes after apply and undo. After apply, keyboard events expand
`docs` and `tests` and select `docs/notes.txt`. Undo consumes the verified
inverse against this newer state. A final Down key must reach the filter
without another focus request.

At each checkpoint the suite checks actual pane allocation, the declared
width decision, drawn labels, selected semantic action and id, open folders,
localized filter, focused accessibility textbox and the selected file's
accessible button and Click support. It rejects missing, malformed,
duplicated or divergent evidence, an incomplete keyboard sequence and
nonzero Cargo exits. A successful command matching zero tests fails.

The Python unit tests exercise evidence-reader failures only. They cannot
produce native acceptance evidence. A complete run requires 64 observations
and eight final keyboard proofs from the host tests.

## Evidence boundaries

| Evidence | Scope |
| --- | --- |
| Semantic and layout | Current checked view, live width declaration and settled host geometry |
| Keyboard | Headless key dispatch and retained filter focus |
| Accessibility | GPUI debug accessibility tree and Rune AccessKit tree |
| OS screen reader | Unknown in this run |
| Native IME composition | Unknown in this run |
| Physical presentation timing | Unknown in this run |

The approval dialog is a separate test window. This does not establish
desktop focus restoration between operating-system windows. The appearance
and language are selected inside isolated test contexts. No system
preferences, keyboard layout or accessibility permissions are changed.

See [Track 1](v2-track1-reusable-review.md) for the shared review contract
and [Track 4](v2-track4-native-perf.md) for earlier native focus, macOS
accessibility, IME and physical-display evidence. Those earlier observations
do not count as passing cells in this regression matrix.

## Integration

The only existing files touched are the two `relay.rs` test modules and
their shared `relay_explorer.rs` fixture. The original review test continues
to grant its unmodified Explorer source. The parity test grants its staged,
localized copy. No production API, dependency or shared roadmap change is
required.

## Local verification on 21 December 2026

On macOS, all 64 observations matched across eight headless sessions on
base `a0abe8624` with this patch. The seven runner unit tests passed.
Rune initially reported 319.96875 pt during a resize to 320 pt. The probe
advances a second bounded set of virtual frames and still requires exact
geometry. No operating system input or physical display timing was measured.
