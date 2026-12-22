"""Offline regression scripts and publication figures that run from an extracted kit."""
import csv
import hashlib
from pathlib import Path
import subprocess
import sys

HERE = Path(__file__).resolve().parent

STUDIES = (
    # keep-sorted start
    "binding-cost/replay.py",
    "binding-suite/replay.py",
    "binding-verified/replay.py",
    "binding-window/replay.py",
    "button-interrupt/replay.py",
    "capture-budget/test_verify.py",
    "capture-release/test_archive.py",
    "capture-release/test_measure.py",
    "custom-press/replay.py",
    "drag-order/replay.py",
    "drain-arrival/test_report.py",
    "drain-async/test_report.py",
    "drain-control/test_report.py",
    "drain-identity/test_report.py",
    "drain-stream/test_report.py",
    "drain-window/test_report.py",
    "event-delivery/test_report.py",
    "focus-policy/replay.py",
    "frame-delivery/test_report.py",
    "frame-submit/test_report.py",
    "gesture-bindings/replay.py",
    "input-drain/test_report.py",
    "input-pacing/test_report.py",
    "input-restart/test_report.py",
    "input-route/test_report.py",
    "launch-memory/test_report.py",
    "listener-press/replay.py",
    "motion-route/test_motion.py",
    "native-voice/replay.py",
    "notify-peers/test_report.py",
    "notify-repeat/test_report.py",
    "notify/replay.py",
    "os-guard/replay.py",
    "overlap-press/replay.py",
    "press-focus/replay.py",
    "reader-alternate/test_report.py",
    "reader-display/test_report.py",
    "reader-hardware/test_report.py",
    "reader-hosts/test_report.py",
    "reader-motion/verify.py",
    "reader-offset/test_report.py",
    "reader-paired/test_report.py",
    "reader-present/test_report.py",
    "reader-replay/test_reader.py",
    "reader-submit/test_report.py",
    "relay/test_report.py",
    "relay/test_transfer.py",
    "relay/test_visible.py",
    "replay-stages/test_report.py",
    "review-scale/repeat.py",
    "review-scale/test_verify.py",
    "rune-wakes/test_report.py",
    "second-review/test_verify.py",
    "sibling-motion/test_rows.py",
    "startup-dispatch/test_report.py",
    "trace-guest/replay.py",
    "trace-lines/probe.py",
    "transfer-native/replay.py",
    "transfer-replay/archived.py",
    "unified-native/replay.py",
    "unified/replay.py",
    "visible-native/replay.py",
    "visible-press/replay.py",
    "vision/replay.py",
    # keep-sorted end
)

CHARTS = (
    # keep-sorted start
    "alternate",
    "arrivals",
    "async",
    "ax",
    "bindings",
    "budget",
    "burst",
    "cadence",
    "clip",
    "clocks",
    "controls",
    "deadlines",
    "delivery",
    "dense",
    "dispatch",
    "drain",
    "focus",
    "frame",
    "geometry",
    "hit",
    "hosts",
    "instant",
    "interrupt",
    "live_bindings",
    "metal",
    "motion",
    "offset",
    "overlap",
    "pacing",
    "paired",
    "peers",
    "policy",
    "present",
    "queued",
    "reader",
    "relay",
    "release",
    "repeat",
    "restart",
    "route",
    "scale",
    "service",
    "siblings",
    "stream",
    "submit",
    "unified",
    "variance",
    "wakes",
    "window",
    "worker",
    # keep-sorted end
)


def run(script, *args):
    result = subprocess.run([sys.executable, "-B", script, *args], cwd=HERE, capture_output=True)
    if result.returncode:
        sys.stderr.buffer.write(result.stdout + result.stderr)
        raise RuntimeError(f"replay failed for {script}")
    return result.stdout


def replay_reviews():
    for study in ("live-review", "mounted-review", "worker-review"):
        raw = HERE / "raw" / study
        samples = sorted(raw.glob("*.json" if study == "live-review" else "*-[123].json"))
        if not samples:
            raise ValueError(f"missing review recordings for {study}")
        run(f"{study}/verify.py", "--snapshot", raw / "sources.json.gz", *samples)

    for script, name, *args in (
        ("desktop-review/replay.py", "desktop-review/commands.csv"),
        ("inbox-desktop/replay.py", "inbox-desktop/commands.csv"),
        ("native-validation/replay.py", "raw/native-validation/final-replay.log", "raw/native-validation"),
        ("second-review/verify.py", "raw/second-review/summary.csv", "--snapshot"),
    ):
        if run(script, *args) != (HERE / name).read_bytes():
            raise ValueError(f"output differs from {name}")

    lines = run("interactive-review/verify.py", "--snapshot").decode().splitlines()
    with (HERE / "tables/comparisons.csv").open() as source:
        expected = [
            f'{row["host"]} {row["metric"]} n={row["n"]} median={row["center"]} us'
            f' range={row["min"]}..{row["max"]}'
            for row in csv.DictReader(source) if row["study"] == "interactive-review"
        ]
    if not expected or sorted(expected) != sorted(lines):
        raise ValueError("interactive review differs from the comparison table")


def verify_manifest(manifest, base, root):
    """Validate recorded bytes, including the staged sources used to build the probes."""
    lines = manifest.read_text().splitlines()
    if not lines:
        raise ValueError(f"empty manifest {manifest}")
    for line in lines:
        expected, name = line.split("  ", 1)
        path = (base / name).resolve()
        if not path.is_relative_to(root) or not path.is_file():
            raise ValueError(f"invalid entry {name} in {manifest}")
        if hashlib.sha256(path.read_bytes()).hexdigest() != expected:
            raise ValueError(f"changed file {name} in {manifest}")


def verify_inputs():
    root = HERE.parents[1]
    if (root / "SHA256SUMS").exists():
        verify_manifest(root / "SHA256SUMS", root, root)
    # Study manifests use the original collection directory as their base.
    raw = HERE / "raw"
    for manifest in sorted(raw.rglob("SHA256SUMS")):
        verify_manifest(manifest, manifest.parent, root)
    for name in ("checksums.sha256", "evidence.sha256"):
        for manifest in sorted(raw.glob(f"*/{name}")):
            study = manifest.parent.name
            base = HERE
            if study in ("native-boundaries", "native-validation"):
                base = root
            elif study in ("binding-suite", "drain-arrival", "drain-async", "drain-control", "drain-identity", "drain-stream",
                           "rune-wakes"):
                base = manifest.parent
            verify_manifest(manifest, base, root)


def replay():
    replay_reviews()
    run("native-boundaries/replay.py", "raw/native-boundaries")
    run("native-geometry/replay.py")
    for script in STUDIES:
        run(script)
    plots = ["first-click/timeline", *(f"figures/{name}" for name in CHARTS)]
    for name in plots:
        if run(f"{name}.py") != (HERE / f"{name}.svg").read_bytes():
            raise ValueError(f"figure differs from the archived SVG for {name}")
    print(f"Replayed {len(STUDIES)} study scripts, checked reviews and native boundaries, and rebuilt {len(plots)} SVGs")
