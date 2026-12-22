"""Package the synthetic Studio project for native-voice/transfer.py."""
from pathlib import Path
import hashlib
import shutil
import sys

here = Path(__file__).resolve().parent
out = Path(sys.argv[1])
(out / "app/crates/host").mkdir(parents=True)
studio = here.parents[2] / "examples/live-studio"
for path in [studio / "main.luau", *studio.glob("components/*.luau")]:
    target = out / "app/examples/live-studio" / path.relative_to(studio)
    target.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(path, target)
# Only in this disposable synthetic fixture. GPUI's multiline editor did
# not appear in the AX tree. Report only known synthetic states on a row.
workspace = out / "app/examples/live-studio/components/workspace.luau"
text = workspace.read_text()
needle = 'entry.person .. " · " .. entry.title'
assert text.count(needle) == 1
workspace.write_text(text.replace(needle, needle + """ .. (if entry.id == "design" then
                " probe:" .. (if state.opened == "design" then "map" else "other")
                .. ":" .. (if state.id == "release" then "release" else "other")
                .. ":" .. (if #state.draft <= 40 and not string.find(state.draft, "[^bcdfghか仮な名êe^]")
                    then state.draft else "other") .. "#" else "")""").replace(
    "opened: string, app:", "id: string, opened: string, app:"))
for name in ("gpui-parallel", "rune-parallel"):
    shutil.copy2(out.parent / name, out / name)
shutil.copyfile(here / "run.py", out / "run.py")

# Reuse the guest-only, target PID and pointer ownership guards.
shared = (here.parent / "os-guard/main.swift").read_text()
relay = (here.parent / "visible-native/probe.swift").read_text()


def section(source, start, end):
    i = source.index(start)
    return source[i:source.index(end, i)]


helpers = (section(shared, "import AppKit", "func sources()")
           + 'func supported() -> Bool { ["com.apple.keylayout.US", "com.apple.keylayout.French"].contains(current()) }\n'
           + section(shared, "enum Failure", "    func focus(")
           + section(shared, "    func check", "    func click")
           + section(shared, "    func key", "    func ime")
           + section(relay, "    func focusSources", "    func run()"))
helpers = helpers.replace("let jp = current() == japanese", "guard supported() else { throw Failure.inputSource }")
helpers = helpers.replace('"jp": jp', '"layout": current()')
helpers = helpers.replace("Thread.sleep(forTimeInterval: seconds)",
                          "RunLoop.current.run(until: Date(timeIntervalSinceNow: seconds))")
helpers = helpers.replace("event.post(tap:", "event.flags = []; event.post(tap:").replace("search-hit", "hit")
guard = relay[relay.index("var model = [CChar]"):]
(out / "main.swift").write_text(helpers + (here / "probe.swift").read_text() + guard)
with (out / "stage.sha256").open("x") as log:
    for path in sorted(out.rglob("*")):
        if path.is_file() and path.name != "stage.sha256":
            print(hashlib.sha256(path.read_bytes()).hexdigest(), "", path.relative_to(out), file=log)
