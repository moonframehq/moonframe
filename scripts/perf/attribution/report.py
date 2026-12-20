#!/usr/bin/env python3
"""Explain Moonframe work offline (Python 3.9+, standard library).

From the repository root:
  python3 scripts/perf/attribution/report.py --self-test
  python3 scripts/perf/attribution/report.py --replay 10000 --json
  python3 scripts/perf/attribution/report.py --trace stderr.log --frames frames.jsonl
  python3 scripts/perf/attribution/report.py --trace - --json < stderr.log

Use a single process per report. For a separate, isolated capture, redirect
stderr with RUST_LOG=moonframe::lists=trace,moonframe::interaction=trace,moonframe::perf=debug
and optionally set MOONFRAME_FRAME_LOG to a fresh absolute path (GPUI
profiler feature). Keep raw logs private. This reader never runs the app.

Input contracts and limitations:
* core perf.rs list viewport and provider revision, workspace.rs applied
  revision and provider timings, app/view.rs frame builds. Default tracing
  text only. Names become per-stream aliases with 1-based source lines.
  Stages count observations, including repeats. Worker-less records are
  grouped by scope only. No duration from wall-clock markers or inference
  from missing stages. Fast animation builds may be absent even at debug.
* frame_log.rs JSONL is cumulative. Compare first to last valid snapshot,
  excluding startup before baseline. Reject counter regressions and clock
  reversals. One snapshot cannot measure a delta. Work uses by_refresh
  histograms, draw uses the global histogram. Compare bucket endpoints to
  a fixed target (default 120 Hz), independent of actual display refresh.
* One pass, 1 MiB per line, first 128 groups per category, 32768 timing
  buckets per snapshot. Excess input is counted. Inspect diagnostics before
  acting. Recommendations rank coverage gaps, measured durations, then
  investigation leads (multiple views per apply, supersession, or as
  many buffered rows outside shown as shown). P1 is highest. Missing
  inputs are listed separately. No cross-log joins, scanout measurement
  or app speedup claims.
* Replay streams N synthetic cycles plus a frame baseline. Elapsed time
  includes fixture generation and analysis, excludes report serialization.
  Expected per cycle: 10 shown, 30 buffered, 3 views run, one work sample
  at 10 ms and one draw sample at 4 ms. No input files required.
  Example with /usr/bin/time -l and Python 3.15.3 on macOS: 10,000 cycles
  took 0.36 s (26.1 MiB peak RSS), 100,000 took 5.49 s (26.5 MiB).
  These fixtures use few groups and buckets. Larger histograms cost more.
"""
import argparse
from collections import Counter
from contextlib import ExitStack
import hashlib
import io
import json
import math
import re
import sys
import time
import unittest

MAX_LINE = 1 << 20
MAX_GROUPS = 128
MAX_BUCKETS = 32768
DEFAULT_NS = 8_333_333
ANSI = re.compile(r"\x1b\[[0-9;]*m")
PREFIX = re.compile(
    r"^(?:[0-9T:.+Z-]+ +)?(?:TRACE|DEBUG|INFO|WARN|ERROR) +" r"moonframe::(lists|interaction|perf): (.*)$"
)
NUM = r"[0-9]{1,20}"
LIST = re.compile(
    rf'list viewport renderer="(gpui|rune)" owner=(.*) count=({NUM}) '
    rf"height=([0-9]+(?:\.[0-9]+)?) shown=({NUM})\.\.({NUM}) "
    rf"built=({NUM})\.\.({NUM}) covered=(true|false)"
)
WORKER = rf"worker=(None|Some\(ThreadId\({NUM}\)\)) dispatch=(None|Some\({NUM}\))"
STAMP = rf"request=({NUM}) generation=({NUM})"
REVISION = re.compile(rf'provider revision at_us={NUM} {WORKER} {STAMP} stage="([a-z_]+)" scope=(.+)')
APPLIED = re.compile(
    rf'applied revision stage="applied" at_us={NUM} scope=(.+) {WORKER} {STAMP} drawn=({NUM})'
)
STAGES = {
    # keep-sorted start
    "accepted",
    "cancelled",
    "invalidated",
    "published",
    "ready",
    "replaced",
    "requested",
    "skipped",
    "stale",
    "started",
    "unchanged",
    # keep-sorted end
}
DURATION = r"([0-9]{1,20})(?:\.([0-9]))?(ns|µs|ms|s)"
PUBLISH = re.compile(rf"provider (.+): published, ({NUM}) views ran in {DURATION}")
BUILD = re.compile(rf"frame: built in {DURATION}")
UNITS = {"ns": 1, "µs": 1000, "ms": 1_000_000, "s": 1_000_000_000}


def require(condition):
    if not condition:
        raise ValueError


def natural(value):
    require(type(value) is int and 0 <= value < 2**64)
    return value


def number(token):
    require(len(token) <= 20)
    return natural(int(token))


def records(stream, stats):
    """Discard an oversized physical line in bounded chunks, even without LF."""
    while raw := stream.readline(MAX_LINE + 1):
        stats["lines"] += 1
        if len(raw) > MAX_LINE:
            stats["oversized"] += 1
            while raw and not raw.endswith(b"\n"):
                raw = stream.readline(MAX_LINE)
            continue
        try:
            yield stats["lines"], raw.decode("utf8").rstrip("\r\n")
        except UnicodeDecodeError:
            stats["malformed"] += 1


def group(groups, key, label, line, stats):
    # Keep no variable-length scope, owner or list string across records.
    digest = hashlib.sha256(key.encode()).digest()
    if digest not in groups:
        if len(groups) >= MAX_GROUPS:
            stats["group_overflow_events"] += 1
            return None
        groups[digest] = {"id": f"{label}-{len(groups)+1}", "first_line": line}
    return groups[digest]


def viewport(body, line, groups, stats):
    match = LIST.fullmatch(body)
    require(match)
    renderer, names, count, height, a, b, c, d, covered = match.groups()
    # Both names are Display fields. Refuse ambiguous field boundaries.
    require(names.count(" list=") == 1 and math.isfinite(float(height)))
    count, a, b, c, d = map(number, (count, a, b, c, d))
    require(a <= b <= count and c <= d <= count)
    require((covered == "true") == (c <= a and b <= d))
    row = group(groups, renderer + ":" + names, "list", line, stats)
    if row is None:
        return
    row["renderer"] = renderer
    overlap = max(0, min(b, d) - max(a, c))
    missing = b - a - overlap
    outside = d - c - overlap
    totals = row.setdefault("totals", Counter())
    totals.update(
        observations=1,
        shown=b - a,
        buffered=d - c,
        outside_shown=outside,
        missing=missing,
        gaps=int(missing > 0),
    )
    if "example" not in row or (missing, outside) > (
        row["example"]["missing"],
        row["example"]["outside_shown"],
    ):
        row["example"] = dict(line=line, shown=[a, b], built=[c, d], missing=missing, outside_shown=outside)


def revision(body, line, groups, stats):
    drawn = None
    if body.startswith("provider revision "):
        match = REVISION.fullmatch(body)
        require(match)
        worker, dispatch, request, generation, stage, scope = match.groups()
        require(stage in STAGES)
    else:
        match = APPLIED.fullmatch(body)
        require(match)
        scope, worker, dispatch, request, generation, drawn = match.groups()
        drawn = number(drawn)
        stage = "applied"
    request, generation = number(request), number(generation)
    row = group(groups, worker + ":" + scope, "provider", line, stats)
    if row is None:
        return
    row["worker_known"] = worker != "None"
    row.setdefault("stages", Counter())[stage] += 1
    event = dict(line=line, stage=stage, request=request, generation=generation)
    row["last_observed"] = event
    if stage in ("cancelled", "stale", "replaced"):
        row["supersession_example"] = event
    if drawn is not None:
        row["views_run"] = row.get("views_run", 0) + drawn
        if "peak_apply" not in row or drawn > row["peak_apply"]["views_run"]:
            row["peak_apply"] = dict(row["last_observed"], views_run=drawn)


def timing(body, line, groups, stats, budget):
    match = PUBLISH.fullmatch(body)
    if match:
        name, views, whole, tenth, unit = match.groups()
        views = number(views)
        kind = "publication"
    else:
        match = BUILD.fullmatch(body)
        require(match)
        whole, tenth, unit = match.groups()
        kind, name, views = "frame_build", "", None
    ns = (10 * int(whole) + int(tenth or 0)) * UNITS[unit] // 10
    row = group(groups, kind + ":" + name, kind, line, stats)
    if row is None:
        return
    row["kind"] = kind
    totals = row.setdefault("totals", Counter())
    totals.update(samples=1, over_target=int(ns > budget), logged_ns=ns)
    if views is not None:
        totals["views_run"] += views
    if "peak_ns" not in row or ns > row["peak_ns"]:
        row.update(peak_ns=ns, peak_line=line)


def trace_report(stream, budget):
    stats = Counter()
    lists, providers, timings = {}, {}, {}
    for line, raw in records(stream, stats):
        event = PREFIX.fullmatch(ANSI.sub("", raw).lstrip())
        if not event:
            stats["ignored"] += 1
            continue
        target, body = event.groups()
        try:
            if target == "lists" and body.startswith("list viewport"):
                viewport(body, line, lists, stats)
            elif target == "interaction" and body.startswith(("provider revision", "applied revision")):
                revision(body, line, providers, stats)
            elif target == "perf" and body.startswith(("provider ", "frame: built")):
                timing(body, line, timings, stats, budget)
            else:
                stats["ignored"] += 1
        except ValueError:
            stats["malformed"] += 1
    return dict(
        diagnostics=stats,
        lists=list(lists.values()),
        providers=list(providers.values()),
        timings=list(timings.values()),
    )


def unique_fields(pairs):
    result = dict(pairs)
    require(len(result) == len(pairs))
    return result


def snapshot(raw):
    data = json.loads(raw, object_pairs_hook=unique_fields, parse_int=number)
    require(isinstance(data, dict))
    stamp = natural(data["unix_ms"])
    buckets = {}

    def add(refresh, histogram):
        require(isinstance(histogram, list))
        for pair in histogram:
            require(isinstance(pair, list) and len(pair) == 2)
            ns, count = map(natural, pair)
            key = (refresh, ns)
            require(count and key not in buckets and len(buckets) < MAX_BUCKETS)
            buckets[key] = count

    add("draw", data["draw"])
    require(isinstance(data["by_refresh"], list))
    seen = set()
    for part in data["by_refresh"]:
        require(isinstance(part, dict))
        refresh = part["refresh_ns"]
        if refresh is not None:
            require(natural(refresh) > 0)
        require(refresh not in seen)
        seen.add(refresh)
        add(refresh, part["work"])
    return stamp, buckets


def distribution(hist, budget):
    n = sum(hist.values())
    if not n:
        return {"samples": 0}
    cumulative = 0
    for ns, count in sorted(hist.items()):
        cumulative += count
        if cumulative * 100 >= n * 95:
            break
    return dict(
        samples=n,
        p95_ns=ns,
        max_ns=max(hist),
        over_target=sum(count for v, count in hist.items() if v > budget),
    )


def frame_report(stream, budget):
    stats = Counter()
    result = {"diagnostics": stats}
    previous = None
    for line, raw in records(stream, stats):
        try:
            stamp, buckets = snapshot(raw)
        except (ValueError, KeyError, RecursionError):
            stats["malformed"] += 1
            continue
        stats["snapshots"] += 1
        if previous is None:
            baseline = buckets
            first = stamp
            result["baseline_line"] = line
        elif stamp <= last or any(buckets.get(k, 0) < v for k, v in previous.items()):
            stats["discontinuities"] += 1
        previous, last = buckets, stamp
        result["last_line"] = line
    if stats["snapshots"] < 2 or stats["discontinuities"]:
        return result
    work, draw = Counter(), Counter()
    for key, count in previous.items():
        refresh, ns = key
        delta = count - baseline.get(key, 0)
        if delta:
            (draw if refresh == "draw" else work)[ns] += delta
    result.update(span_ms=last - first, work=distribution(work, budget), draw=distribution(draw, budget))
    return result


LIMITS = [
    "List ranges describe typed buffers. Native row construction and reuse are unknown.",
    "GPUI height may be provisional. Rune samples during refill. Gaps can be transient.",
    "Provider stages count events. Applied views count workspace evaluations. Paint is unknown.",
    "Logged timings can be filtered, rounded or nested. Do not sum across categories.",
    "No causal join to frames or evidence of physical presentation.",
]


def analyze(trace=None, frames=None, budget=DEFAULT_NS):
    result = dict(schema_version=1, target_ns=budget, limits=LIMITS)
    activity = trace_report(trace, budget) if trace is not None else {}
    frame = frame_report(frames, budget) if frames is not None else {}
    result.update(trace=activity or None, frames=frame or None)
    missing, leads = [], []

    def advise(priority, code, source, evidence, action):
        leads.append(dict(priority=priority, code=code, source=source, evidence=evidence, action=action))

    for name, source in (("trace", activity), ("frames", frame)):
        stats = source.get("diagnostics", {})
        skipped = {k: v for k, v in stats.items() if k not in ("lines", "ignored", "snapshots")}
        if skipped:
            advise(
                1,
                "check_input",
                name,
                skipped,
                "Check record format and limits. Isolate one process in a fresh log before comparing.",
            )
    for metric in ("work", "draw"):
        dist = frame.get(metric, {})
        if not dist:
            missing.append("frames." + metric)
        elif dist["samples"] and dist["over_target"]:
            advise(
                2,
                "profile_" + metric,
                "frames." + metric,
                dist,
                "Profile GPUI " + metric + " in an isolated replay. Compare p95 at the same target.",
            )
    for name in ("timings", "lists", "providers"):
        if not activity.get(name):
            missing.append("trace." + name)
    for row in activity.get("timings", []):
        if row["totals"]["over_target"]:
            action = (
                "Profile workspace publication and dependent view evaluation."
                if row["kind"] == "publication"
                else "Profile app/view.rs build separately from layout and paint."
            )
            advise(
                2,
                "profile_" + row["kind"],
                row["id"],
                dict(line=row["peak_line"], peak_ns=row["peak_ns"], **row["totals"]),
                action,
            )
    for row in activity.get("lists", []):
        totals = row["totals"]
        if totals["gaps"]:
            advise(
                1,
                "check_refill",
                row["id"],
                dict(**totals, example=row["example"]),
                "Replay scroll and resize. Check whether refill restores coverage after layout.",
            )
        elif totals["outside_shown"] >= totals["shown"] > 0:
            advise(
                4,
                "measure_mounts",
                row["id"],
                dict(**totals, example=row["example"]),
                "Count native mounts under the current clip before changing overscan.",
            )
    for row in activity.get("providers", []):
        stages = row["stages"]
        if row.get("peak_apply", {}).get("views_run", 0) > 1:
            advise(
                3,
                "inspect_fanout",
                row["id"],
                row["peak_apply"],
                "Trace dependent views for this apply. Check which reads require reevaluation.",
            )
        if "supersession_example" in row:
            advise(
                3,
                "inspect_supersession",
                row["id"],
                dict(example=row["supersession_example"], **stages),
                "Check cancellation points and coalescing in a burst replay. Supersession may be expected.",
            )
    if missing:
        advise(
            5,
            "capture_missing",
            "inputs",
            dict(missing=missing),
            "For missing signals see --help for RUST_LOG targets and profiler capture instructions.",
        )
    result["missing"] = missing
    result["recommendations"] = sorted(leads, key=lambda lead: lead["priority"])
    return result


def human(result):
    lines = [f"Moonframe | target {result['target_ns']/1e6:.4f} ms"]
    if "replay" in result:
        lines.append("Synthetic replay " + json.dumps(result["replay"]))
    for key in ("frames", "trace"):
        source = result[key]
        if not source:
            lines.append(f"{key} unavailable")
            continue
        lines.append(f"{key} input {dict(source['diagnostics'])}")
        if key == "frames":
            if "span_ms" in source:
                lines.append(
                    f"  lines {source['baseline_line']}–{source['last_line']} over {source['span_ms']} ms"
                )
                for metric in ("work", "draw"):
                    dist = source[metric]
                    detail = f"  {metric} {dist['samples']} samples"
                    if dist["samples"]:
                        detail += (
                            f", p95 {dist['p95_ns']/1e6:.3f} ms, max {dist['max_ns']/1e6:.3f} ms, "
                            f"{dist['over_target']} over target"
                        )
                    lines.append(detail)
            continue
        for row in source["lists"]:
            t = row["totals"]
            lines.append(
                f"  {row['id']} {row['renderer']} line {row['first_line']} | "
                f"{t['observations']} observations, {t['shown']} shown, {t['buffered']} buffered, "
                f"{t['outside_shown']} outside shown, {t['missing']} missing in {t['gaps']} gaps"
            )
        for row in source["providers"]:
            views = row.get("views_run", "unknown")
            last = row["last_observed"]
            counts = ", ".join(f"{stage} {n}" for stage, n in row["stages"].items())
            worker = "" if row["worker_known"] else " (worker unknown)"
            lines.append(
                f"  {row['id']}{worker} line {row['first_line']} | {counts}, "
                f"views run on apply {views}, last {last['stage']} request {last['request']} "
                f"generation {last['generation']} at line {last['line']}"
            )
        for row in source["timings"]:
            t = row["totals"]
            lines.append(
                f"  {row['id']} | {t['samples']} samples, {t['over_target']} over target, "
                f"peak {row['peak_ns']/1e6:.3f} ms at line {row['peak_line']}"
            )
    lines.append("Recommendations" if result["recommendations"] else "No thresholds triggered")
    for item in result["recommendations"]:
        lines.append(
            f"  P{item['priority']} {item['source']} | {item['action']} {json.dumps(item['evidence'])}"
        )
    return "\n".join(lines + result["limits"])


# Synthetic replay uses the same byte-stream reader as the CLI.
SECRET = "secret@example.invalid"
VIEWPORT = (
    f'2026-12-10T12:00:00.011Z TRACE moonframe::lists: list viewport renderer="gpui" '
    f"owner=/private/{SECRET} list=inbox 1 count=1000 height=200.0 shown=20..30 built=10..40 covered=true\n"
)
IDENTITY = "worker=Some(ThreadId(9)) dispatch=Some(4)"
INTERACTION = "TRACE moonframe::interaction: "


def cycle(n):
    stamp = f"request={n} generation={n+2}"
    return (
        VIEWPORT
        + f'{INTERACTION}provider revision at_us=1234 {IDENTITY} {stamp} stage="started" scope={SECRET}\n'
        + f'{INTERACTION}applied revision stage="applied" at_us=1244 scope={SECRET} {IDENTITY} {stamp} drawn=3\n'
        + f" DEBUG moonframe::perf: provider {SECRET}: published, 3 views ran in 920.1µs\n"
        + " INFO moonframe::perf: frame: built in 8.9ms\n"
    )


def sample(n):
    draw = [[4_000_000, n]] if n else []
    return (
        json.dumps(
            dict(
                unix_ms=1700000000000 + n * 250,
                draw=draw,
                present_interval=[],
                input_latency=[],
                dirty_to_present=[],
                by_refresh=[
                    dict(
                        refresh_ns=DEFAULT_NS,
                        drawn=n,
                        late=n,
                        on_time=0,
                        missed_refreshes=n,
                        unmeasured=0,
                        draw=draw,
                        input_work=[],
                        work=[[10_000_000, n]] if n else [],
                    )
                ],
            )
        )
        + "\n"
    )


class Generated:
    def __init__(self, chunks):
        self.lines = (line for chunk in chunks for line in chunk.encode().splitlines(True))

    def readline(self, size):
        line = next(self.lines, b"")
        require(len(line) <= size)
        return line


def replay(n, budget):
    start = time.perf_counter()
    result = analyze(
        Generated(cycle(i) for i in range(1, n + 1)), Generated(sample(i) for i in range(n + 1)), budget
    )
    elapsed = time.perf_counter() - start
    result["replay"] = dict(
        cycles=n, lines=6 * n + 1, seconds=round(elapsed, 6), lines_per_second=round((6 * n + 1) / elapsed)
    )
    return result


def stream(text):
    return io.BytesIO(text.encode())


class SyntheticTests(unittest.TestCase):
    def test_replay(self):
        result = replay(5, DEFAULT_NS)
        self.assertEqual(result["frames"]["work"]["over_target"], 5)
        self.assertEqual(result["frames"]["draw"]["over_target"], 0)
        self.assertEqual(result["trace"]["providers"][0]["views_run"], 15)
        self.assertEqual(result["trace"]["lists"][0]["totals"]["outside_shown"], 100)
        self.assertEqual(result["trace"]["timings"][0]["peak_ns"], 920100)
        self.assertFalse(result["missing"])
        self.assertNotIn(SECRET, human(result) + json.dumps(result))
        self.assertNotIn("/private", human(result) + json.dumps(result))

    def test_refill(self):
        rune = VIEWPORT.replace("gpui", "rune").replace("10..40", "25..45").replace("true", "false")
        result = analyze(stream(VIEWPORT + rune + rune.replace("false", "true")))
        self.assertEqual(result["trace"]["diagnostics"]["malformed"], 1)
        urgent = {item["code"] for item in result["recommendations"] if item["priority"] == 1}
        self.assertEqual(urgent, {"check_input", "check_refill"})
        totals = result["trace"]["lists"][1]["totals"]
        self.assertEqual((totals["missing"], totals["outside_shown"]), (5, 15))

    def test_identity(self):
        other = cycle(2).replace("ThreadId(9)", "ThreadId(13)").replace("started", "cancelled")
        text = cycle(2) + other + cycle(3).replace("Some(ThreadId(9))", "None")
        text += f'{INTERACTION}at_us=1247 renderer="gpui" stage="delivery_done" window=1 scope={SECRET} drawn=3 {IDENTITY} request=2 generation=4\n'
        result = analyze(stream(text.replace("TRACE", "\033[35mTRACE\033[0m")))
        one, two, offline = result["trace"]["providers"]
        self.assertEqual(one["views_run"], 3)
        self.assertEqual(two["stages"]["cancelled"], 1)
        self.assertFalse(offline["worker_known"])
        self.assertIn("inspect_supersession", [i["code"] for i in result["recommendations"]])

    def test_unknown_fields(self):
        injected = cycle(1).replace('"started"', f'"{SECRET}"').replace("drawn=3", f"drawn={SECRET}")
        injected += VIEWPORT.replace("gpui", SECRET)
        frames = sample(1) + sample(2).replace("4000000", "false") + sample(3)
        result = analyze(stream(injected), stream(frames))
        self.assertEqual(result["trace"]["diagnostics"]["malformed"], 3)
        self.assertEqual(result["frames"]["diagnostics"]["malformed"], 1)
        self.assertFalse(result["trace"]["providers"])
        self.assertNotIn(SECRET, json.dumps(result) + human(result))

    def test_missing(self):
        result = analyze(stream("unrelated\n"), stream(sample(100)))
        self.assertIn("frames.work", result["missing"])
        self.assertIn("trace.providers", result["missing"])
        self.assertNotIn("draw", result["frames"])
        self.assertEqual(analyze(stream(""))["recommendations"][0]["code"], "capture_missing")

    def test_idle(self):
        idle = sample(0) + sample(0).replace("1700000000000", "1700000000250")
        result = analyze(frames=stream(idle))
        self.assertEqual(result["frames"]["work"], {"samples": 0})
        self.assertNotIn("frames.work", result["missing"])
        self.assertNotIn("profile_work", [i["code"] for i in result["recommendations"]])

    def test_malformed(self):
        raw = (
            b"x" * (MAX_LINE * 2)
            + VIEWPORT.encode()
            + b"\xff\n"
            + VIEWPORT.replace("20..30", "35..30").encode()
            + cycle(1).encode()
        )
        frames = '{"unix_ms":true}\n' + sample(0) + sample(1) + '{"draw":'
        result = analyze(io.BytesIO(raw), stream(frames))
        stats = result["trace"]["diagnostics"]
        self.assertEqual((stats["malformed"], stats["oversized"]), (2, 1))
        self.assertEqual(result["trace"]["lists"][0]["first_line"], 4)
        self.assertEqual(result["frames"]["diagnostics"]["malformed"], 2)
        self.assertEqual(result["frames"]["work"]["samples"], 1)

    def test_limits(self):
        trace = Generated(VIEWPORT.replace(SECRET, str(i)) for i in range(MAX_GROUPS + 3))
        result = analyze(trace)["trace"]
        self.assertEqual(len(result["lists"]), MAX_GROUPS)
        self.assertEqual(result["diagnostics"]["group_overflow_events"], 3)

    def test_snapshots(self):
        end = json.loads(sample(12))
        end["by_refresh"].append(dict(refresh_ns=None, work=[[11_000_000, 1]]))
        result = analyze(frames=stream(sample(10) + sample(11) + json.dumps(end)), budget=10_000_000)
        self.assertEqual(
            result["frames"]["work"], dict(samples=3, over_target=1, p95_ns=11_000_000, max_ns=11_000_000)
        )
        self.assertEqual(result["frames"]["draw"]["samples"], 2)
        end["by_refresh"][0]["work"] = []
        for bad in (sample(9), json.dumps(end)):
            reset = analyze(frames=stream(sample(10) + bad))
            self.assertNotIn("work", reset["frames"])
            self.assertEqual(reset["frames"]["diagnostics"]["discontinuities"], 1)


def main():
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter
    )
    parser.add_argument("--trace", help="tracing stderr, or - for stdin")
    parser.add_argument("--frames", help="GPUI frame log, or - for stdin")
    parser.add_argument("--target-ms", type=float, help="comparison target in milliseconds")
    parser.add_argument("--json", action="store_true", help="emit schema version 1 JSON")
    parser.add_argument("--self-test", action="store_true", help="run embedded synthetic regressions")
    parser.add_argument("--replay", type=int, metavar="N", help="benchmark N synthetic cycles")
    args = parser.parse_args()
    if sum([args.self_test, args.replay is not None, bool(args.trace or args.frames)]) != 1:
        parser.error("choose log inputs, --self-test or --replay N")
    if args.trace == args.frames == "-":
        parser.error("only one stream can read stdin")
    budget = DEFAULT_NS
    if args.target_ms is not None:
        if not 0.000001 <= args.target_ms <= 60_000:
            parser.error("target must be between 1 ns and 60 s")
        budget = round(args.target_ms * 1e6)
    if args.self_test:
        suite = unittest.defaultTestLoader.loadTestsFromTestCase(SyntheticTests)
        return int(not unittest.TextTestRunner(verbosity=2).run(suite).wasSuccessful())
    if args.replay is not None:
        if args.replay < 1:
            parser.error("replay requires a positive cycle count")
        result = replay(args.replay, budget)
    else:
        with ExitStack() as stack:

            def source(path):
                if path is None:
                    return None
                if path == "-":
                    return sys.stdin.buffer
                return stack.enter_context(open(path, "rb"))

            try:
                result = analyze(source(args.trace), source(args.frames), budget)
            except OSError:
                parser.error("cannot open or read input log")
    print(json.dumps(result, indent=2, allow_nan=False) if args.json else human(result))
    return 0


if __name__ == "__main__":
    sys.exit(main())
