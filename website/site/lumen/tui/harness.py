"""Headless ACP benchmark. Requires the pinned Sheprd evaluator on PYTHONPATH."""

import argparse
import json
from pathlib import Path
import socket
import subprocess
import sys
import tempfile
import time

from harness_eval import extra, isolation, runner
from stream import DEFAULT_APPS, MOCK, MODEL, copilot_env, delivery, mock_server, read_report

AGENTS = DEFAULT_APPS


def configure(agent, url):
    if agent in ("lumen", "codex"):
        env = runner.prepare(runner.HOME, url, agent)
        env["PATH"] = runner.PATH
        return env, []
    env = dict(PATH=runner.PATH, HOME=str(runner.HOME), LANG="C.UTF-8",
               XDG_STATE_HOME=str(runner.HOME / "s"), XDG_CONFIG_HOME=str(runner.HOME / "cfg"))
    if agent == "copilot":
        env.update(copilot_env(url))
        return env, []
    flags = extra.setup(agent, runner.HOME, env, url, responses=agent != "claude")
    if agent == "claude":
        env["ANTHROPIC_MODEL"] = MODEL
    return env, flags


def prompt(client, text, answer):
    parts = {}
    first = outcome = None
    start = time.monotonic_ns()
    client.command("prompt", text=text)
    for change in client.changes():  # Stops on the protocol's idle event.
        entry = change.get("entry", {})
        kind = entry.get("kind", {})
        if "permission" in change or kind.get("type") == "tool":
            raise ValueError("unexpected tool or permission")
        if kind.get("type") == "agent":
            parts[entry["id"]] = kind["text"]
        elif change.get("change") == "append" and change["id"] in parts:
            parts[change["id"]] += change["text"]
        elif kind.get("type") == "turn":
            outcome = kind.get("end")
        if first is None and any(parts.values()):
            first = time.monotonic_ns()
    idle = time.monotonic_ns()
    if first is None or outcome != "done" or "".join(parts.values()) != answer:
        raise ValueError(f"incomplete turn, outcome {outcome}, received {len(parts)} entries")
    return start, first, idle


def run(app, turns, pace):
    if socket.if_nameindex() != [(1, "lo")]:
        raise RuntimeError("expected isolated loopback")
    runner.HOME.mkdir(mode=0o700)
    runner.WORK.mkdir(mode=0o700)
    row = dict(app=app, pace_ms=pace, samples=[])
    agent = isolation.bridge(app)
    deadline = time.monotonic() + 120 + turns * (1 + .012 * pace)
    with mock_server(app, turns, *delivery(pace)) as (server, hello):
        env, flags = configure(agent, f'http://127.0.0.1:{hello["port"]}/v1')
        with runner.chat(agent, env, flags, deadline, row) as (client, monitor):
            for i, ((text, _, _), answer) in enumerate(zip(hello["script"], hello["answers"], strict=True), 1):
                start, first, idle = prompt(client, text, answer)
                server.stdin.write(b"S")
                server.stdin.flush()
                stats = read_report(server)
                if stats["turn"] != i or not start < stats["arrived"] <= stats["send_ns"] <= first <= idle:
                    raise ValueError("unexpected generation or timestamp")
                sample = dict(turn=i, first_ms=(first-start)/1e6, idle_ms=(idle-start)/1e6,
                              request_ms=(stats["arrived"]-start)/1e6, request_bytes=stats["bytes"],
                              send_ms=(stats["send_ns"]-start)/1e6,
                              tools=stats["tools"], server_first_us=stats["first_ns"]/1000,
                              server_span_us=stats["span_ns"]/1000)
                if i in (1, 10, 50, turns):
                    time.sleep(.15)
                    monitor.mark("idle")
                    sample["pss_mib"] = monitor.result()["idle_mib"]
                    if not sample["pss_mib"]:
                        raise ValueError("missing process-tree memory sample")
                row["samples"].append(sample)
            row["titles"] = stats["titles"]
    if len(row["samples"]) != turns or row["resources"]["swapped"] is not False:
        raise ValueError("incomplete or swapped session")
    return row


def attempt(app, mounts, turns, pace):
    # Keep the evaluator's network, process and filesystem isolation, replacing
    # only its Python entry point with the Rust-backed benchmark.
    with tempfile.TemporaryDirectory() as scratch:
        cmd = isolation.sandbox(mounts, False, scratch)
        if cmd[-2] != "-c":
            raise RuntimeError("incompatible evaluator")
        cmd[-2:] = ["/bench/harness.py", "--inside", "--turns", str(turns), "--pace-ms", str(pace), app]
        data = subprocess.check_output(cmd, env={"PATH": runner.PATH},
                                       timeout=150 + turns * (1 + .012 * pace))
        return json.loads(data)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--helper", type=Path)
    parser.add_argument("--turns", type=int, default=100)
    parser.add_argument("--rounds", type=int, default=1)
    parser.add_argument("--pace-ms", type=int, default=0, help="delay between text events, zero for burst")
    parser.add_argument("--inside", action="store_true", help=argparse.SUPPRESS)
    parser.add_argument("apps", nargs="*", default=AGENTS)
    args = parser.parse_args()
    if not 1 <= args.turns <= 999 or not 0 <= args.pace_ms <= 1000 or args.rounds < 1:
        parser.error("expected 1–999 turns, 0–1000 ms pacing and at least one round")
    if not set(args.apps) <= set(AGENTS) or len(set(args.apps)) != len(args.apps):
        parser.error("unknown or duplicate agent")
    if args.inside:
        print(json.dumps(run(args.apps[0], args.turns, args.pace_ms)))
        return
    if not args.helper:
        parser.error("provide --helper pointing to a Lumen-enabled sheprd-acp")
    files = [(Path(__file__).with_name(n).resolve(), "/bench/" + n)
             for n in ("compare.py", "stream.py", "harness.py")]
    files.append((MOCK, "/target/release/lm-mock"))
    with tempfile.TemporaryDirectory() as root:
        helper, helper_hash = isolation.snapshot(args.helper, root)
        files.append((helper, "/bench/bin/sheprd-acp"))
        binaries = {}
        for app in args.apps:
            if app == "lumen":
                binaries[app] = ([], helper_hash)
                continue
            exe = isolation.executable([app])
            if not exe:
                raise FileNotFoundError(app)
            (source, dest), = isolation.bindings(app, exe)
            copy, digest = isolation.snapshot(source, root)
            binaries[app] = ([(copy, dest)], digest)
        for n in range(args.rounds):
            offset = n % len(args.apps)
            for name in args.apps[offset:] + args.apps[:offset]:
                print(n, name, file=sys.stderr, flush=True)
                mounts, digest = binaries[name]
                row = attempt(name, files + mounts, args.turns, args.pace_ms)
                row.update(round=n, helper_sha256_prefix=helper_hash, binary_sha256_prefix=digest)
                print(json.dumps(row, separators=(",", ":")), flush=True)


if __name__ == "__main__":
    main()
