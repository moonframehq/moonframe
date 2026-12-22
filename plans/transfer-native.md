# Where does the next key go in Studio?

17 December 2026, Live Studio at 451d5043. **GPUI continued writing
without a click. Rune required a click back into the draft** in these
runs. The [previous replay](unified-native.md) clicked back before typing.
The [human protocol](../scripts/explorer/transfer-native/trial.md) is
unrun. No one was recruited and no human expectations were measured.

## Guest keyboard and focus

Three paired scripted runs used real GPUI and Rune windows, guest CGEvents
and external macOS accessibility (AX) queries on a reserved VirtualMac
running macOS 27.2. All used local Studio rules and synthetic data.
Open Map legend, type b, inspect Friday release at 239 pt, request stacking,
click back into the draft during preview and type c. The
[ordinary keys](../scripts/explorer/raw/transfer-native/keys.jsonl) then gave
these draft values. Each row starts after a decision and before refocusing.

| Decision and first key | GPUI before → after | Rune before → after | Next edit after clicking back, GPUI / Rune |
| --- | --- | --- | --- |
| Reject, d | bc → bcd | bc → bc | f gave bcdf / bcf |
| Approve fresh change, g | bcdf → bcdfg | bcf → bcf | h gave bcdfgh / bcfh |
| Approve undo, b | bcdfgh → bcdfghb | bcfh → bcfh | Left, Delete, c gave bcdfgcb / bcch |

GPUI reported AXWindow through both the app and system focus queries.
The tree exposed the filter. Neither multiline field was found by the
probe. A [disposable Luau copy](../scripts/explorer/transfer-native/stage.py)
added a test label to Map legend with synthetic draft, opened and inspected
state. GPUI draft clicks used the row and Stack button geometry. The label
shows delivery to Luau, not the editor's accessible value or selection.

Rune exposed the draft as AXTextArea. After each decision its focused flag
was false and both focus queries returned −25212. Clicking the field
restored AXTextArea focus. Its value agreed with the test label. A separate
[unchanged Luau run](../scripts/explorer/raw/transfer-native/bundle.jsonl)
showed the same Rune behavior. The probes do not establish where every
unaccepted key went, or whether users want automatic focus restoration.

All six paired journeys kept Map legend open while inspecting Friday release.
Across those and the extra Rune run, samples of message-line.luau at roughly
20 ms intervals showed only the original digest through rejection, then
35ad18d6… → 0e63d7c8… → 35ad18d6… across apply and undo. Sampling can
miss short writes. No physical timing, presentation or screen reader test.

## Composition boundary

The [AppKit driver](../scripts/explorer/visible-native/Mark.m) consumes
three V events. It marks か, replaces it with かな, then directly inserts
仮名 and unmarks on the current first responder. Both hosts reported
marked lengths 1, 2, 0. The draft remained b during both marks.

* [Reject between replacement and insert](../scripts/explorer/raw/transfer-native/marked.jsonl).
  GPUI reported bかな at rejection and bかな仮名 after the forced insert.
  Rune reported b at both stops. Do not infer an IME duplication or loss
  bug. This driver forces insertion even after focus changes.
* [Insert before rejection](../scripts/explorer/raw/transfer-native/control.jsonl).
  Both reported b仮名 through rejection. After undo and explicit refocus,
  guest French keyboard events for circumflex then e inserted ê once on
  each host. No Japanese candidate session or layout switch was attempted.

## Reproduce

Offline from the checkout or extracted kit, run
`python3 -B scripts/explorer/transfer-native/replay.py`. It checks guest
hashes and recorded behavior, including discrepancies. The
[raw directory](../scripts/explorer/raw/transfer-native/) includes two
startup pairs (pilot and ready) with no Studio controls because app/
beside the binary overrode the disposable project. Moving it under fixture/
fixed discovery. In bundle, GPUI stopped before typing when no draft AX
field appeared. The witness manifest covers keys and marked. The current
control stage also permits accented text and the control sequence.
Two guest connection resets preceded setup. Binaries are excluded.

For a new macOS run, build sequentially from the checkout.

```sh
out=$(mktemp -d)
p=scripts/explorer/transfer-native
bash "$p/build.sh" "$out" gpui
bash "$p/build.sh" "$out" rune
python3 -B "$p/stage.py" "$out/guest"
```

Use only an idle, exclusively claimed moonframe-cast with existing AX
and event permissions, VoiceOver off and the French layout. Follow
[guest transfer and restoration](visible-native.md#reproduce) with the
same helper and a fresh directory. In that guest directory only, run

```sh
set -e
shasum -a 256 -c stage.sha256
swiftc main.swift -o probe
original=$(./probe 0)
for mode in keys mark control; do
    python3 -B run.py "$mode" > "$mode.jsonl"
    test "$(./probe 0)" = "$original"
done
```

Check both process records for code 0 and restoration. Save results
separately, remove guest scratch, restore the previous VM state and
release. The [restoration log](../scripts/explorer/raw/transfer-native/restore.log)
records the guest hashes, process check and final suspended state.
