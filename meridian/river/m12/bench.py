"""Measure the installed ARM64 worker, including durable acknowledgements."""

import json
from pathlib import Path
from statistics import median, quantiles
import sys
from time import perf_counter_ns

from check_apps import Apps, require_disposable_home

sys.path.insert(0, str(Path(__file__).resolve().parent / "view"))
from controls import Editor, Scene


def report(name, samples):
    print(f"{name} ({len(samples)} samples), median {median(samples):.1f} µs, "
          f"p95 {quantiles(samples, n=100)[94]:.1f} µs")


def measure(name):
    client = Apps()
    samples = []
    try:
        client.start(name)
        for index in range(1050):
            start = perf_counter_ns()
            if name == "convert":
                client.send(value=str(index))
            else:
                client.send("Add")
            if index >= 50:
                samples.append((perf_counter_ns() - start) / 1000)
    finally:
        client.doCleanups()
    report(name, samples)


def bursts():
    """Replay eight Add clicks, receiving the first reply after the last click."""
    client = Apps()
    samples = []
    try:
        client.start("tally")
        editor = Editor()
        editor.accept(Scene.decode(json.dumps(client.scene).encode() + b"\n"))
        editor.focus(True, True, True)
        target, = (n["target"] for n in client.nodes if n.get("label") == "Add")
        start_count, = (int(n["text"]) for n in client.nodes if n["style"] == "result")
        for index in range(130):
            start = perf_counter_ns()
            client.assertTrue(editor.click(target))
            stream = client.child.stdin
            stream.write(editor.next_packet())
            stream.flush()
            for _ in range(7):
                client.assertTrue(editor.click(target))
            commits = 0
            while editor.busy:
                reply = Scene.decode(client.child.stdout.readline(65537), editor.scene)
                client.assertEqual(reply.state, "saved")
                editor.accept(reply)
                commits += 1
                request = editor.next_packet()
                if request:
                    stream.write(request)
                    stream.flush()
            elapsed = (perf_counter_ns() - start) / 1000
            expected = start_count + 8 * (index + 1)
            client.assertEqual(reply.children[0]["children"][1]["text"], str(expected))
            if index >= 10:
                samples.append(elapsed)
    finally:
        client.doCleanups()
    report(f"tally x8 ({commits} commits)", samples)


if __name__ == "__main__":
    require_disposable_home()
    measure("convert")
    measure("tally")
    bursts()
