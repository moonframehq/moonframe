"""Measure headless or interactive Lumen process RSS across repeated compactions."""

import argparse
import json
from pathlib import Path
import shutil
import signal
import subprocess
import tempfile

import psutil

from compare import LM
from native import lumen_turn, timeout
from test_session import answer, replay, tool
from test_terminal import TerminalDriver


def pane_process(terminal, binary):
    pid = int(terminal.tmux("display-message", "-p", "#{pane_pid}"))
    client = psutil.Process(pid)
    if not binary.samefile(client.exe()):
        raise RuntimeError("tmux pane is not running the requested executable")
    return client


def measure_switch(binary):
    turns = 100
    batches = []
    for i in range(turns):
        if i % 5 == 0:
            batches.append(tool("panel", sequence=i + 1, id="progress", title="Progress",
                                rows=[dict(kind="text", text=f"Stage{i:04}")]))
        batches.append(answer("0123456789abcdef " * 800 + f"DONE{i:04}"))

    terminal = TerminalDriver()
    with terminal.chat(*batches, binary=binary) as requests:
        client = pane_process(terminal, binary)
        for i in range(turns):
            model = "gpt-demo-review" if i % 2 else "gpt-demo-fast"
            if i:
                terminal.keys("C-k", model)
                terminal.expect("›   " + model)
                terminal.keys("Enter")
                terminal.expect(model, "Ask Lumen")
            terminal.keys(f"turn{i:04}", "Enter")
            terminal.expect(f"DONE{i:04}", "Ask Lumen", f"Stage{i - i % 5:04}")
            request = requests[-1]
            if request["model"] != model:
                raise ValueError(f"wrong model at turn {i + 1}")
            items = request["input"]
            calls = [x["call_id"] for x in items if x.get("type") == "function_call"]
            outputs = [x["call_id"] for x in items if x.get("type") == "function_call_output"]
            if calls != outputs or len(calls) != len(set(calls)):
                raise ValueError(f"broken tool history at turn {i + 1}")
            if i + 1 in (1, 10) or (i + 1) % 25 == 0:
                print(binary, i + 1, len(items), client.memory_info().rss // 1024)
            request.clear()


def measure_chat(binary):
    turns = 180
    payload = "".join(f"ROW{i:04} " + "abcdefg " * 7 + "\n" for i in range(750))
    terminal = TerminalDriver()

    def respond(stream):
        stream.write(answer(payload + f"DONE{len(requests):04}"))

    with terminal.chat(*([respond] * turns), binary=binary, height=30) as requests:
        client = pane_process(terminal, binary)
        for i in range(1, turns + 1):
            prompt, marker = f"turn{i:04}", f"DONE{i:04}"
            terminal.keys(prompt, "Enter")
            terminal.expect(marker, "Ask Lumen")
            if len(requests) != i or requests[-1]["input"][-1]["content"][0]["text"] != prompt:
                raise ValueError(f"wrong prompt at turn {i}")
            if i in (1, 10) or i % 30 == 0:
                print(binary, i, len(requests[-1]["input"]), client.memory_info().rss // 1024)
            requests[-1].clear()
            if i % 30 == 0:
                terminal.keys("Home")
                terminal.expect("History")
                terminal.tmux("resize-window", "-x", "40", "-y", "13")
                terminal.expect("History")
                terminal.keys("End")
                terminal.expect(marker)
                terminal.tmux("resize-window", "-x", "92", "-y", "30")


def measure(binary):
    text = "a" * 48_000
    turns = 120
    replies = [answer(text)] * turns
    with tempfile.TemporaryDirectory() as root, replay(*replies) as (url, requests):
        env = dict(HOME=root, OPENAI_BASE_URL=url, OPENAI_MODEL="gpt-5.4")
        with subprocess.Popen([binary.resolve(), "--headless"], cwd=root, env=env,
                              stdin=subprocess.PIPE, stdout=subprocess.PIPE) as proc:
            try:
                signal.alarm(10)
                if json.loads(proc.stdout.readline()) != {"type": "ready"}:
                    raise ValueError("missing ready event")
                client = psutil.Process(proc.pid)
                for turn in range(1, turns + 1):
                    signal.alarm(10)
                    if "".join(lumen_turn(proc, f"turn {turn}")) != text:
                        raise ValueError("reply mismatch")
                    if len(requests) != turn:
                        raise ValueError("unexpected request count")
                    if turn in (1, 25, 50, 100, turns):
                        print(binary, turn, len(requests[-1]["input"]), client.memory_info().rss // 1024)
                    # The fixture indexes replies by request count. Release the payload only.
                    requests[-1].clear()
                proc.stdin.close()
                if proc.wait(timeout=5):
                    raise RuntimeError("client failed")
            finally:
                signal.alarm(0)
                if proc.poll() is None:
                    proc.kill()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--chat", dest="run", action="store_const", const=measure_chat,
                      help="drive the interactive client in tmux")
    mode.add_argument("--switch", dest="run", action="store_const", const=measure_switch,
                      help="alternate models and update the side pane in tmux")
    parser.set_defaults(run=measure)
    parser.add_argument("binaries", nargs="*", type=Path, default=[LM])
    args = parser.parse_args()
    if args.run is not measure and not shutil.which("tmux"):
        parser.error("interactive tests require tmux")
    signal.signal(signal.SIGALRM, timeout)
    print("binary turn input_messages rss_kib")
    for binary in args.binaries:
        args.run(binary)
