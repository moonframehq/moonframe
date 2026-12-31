#!/usr/bin/env python3
"""Linux: python3 scripts/bench-mcp.py PATH/TO/moonframe [PATH/TO/moonframe-mcp]

Compare binaries built with the same features. Keep a representative set of
stdio servers alive together, without starting a model or opening a window.
File PSS here includes code that an open window might share with the servers.
"""

import argparse
from contextlib import ExitStack
import json
from pathlib import Path
import select
import socket
import subprocess
import tempfile
import time


def send(proc, method, request=None, **params):
    msg = dict(jsonrpc="2.0", method=method, params=params)
    if request is not None:
        msg["id"] = request
    proc.stdin.write(json.dumps(msg) + "\n")
    proc.stdin.flush()


def receive(proc, request):
    if not select.select([proc.stdout], [], [], 10)[0]:
        raise TimeoutError(proc.args)
    reply = json.loads(proc.stdout.readline())
    assert reply["id"] == request, reply
    return reply["result"]


def memory(proc):
    lines = Path(f"/proc/{proc.pid}/smaps_rollup").read_text().splitlines()[1:]
    return {line.split(":")[0]: int(line.split()[1]) for line in lines}


def run(binary):
    with ExitStack() as stack:
        home = Path(stack.enter_context(tempfile.TemporaryDirectory()))
        endpoint = home / "app.sock"
        listener = stack.enter_context(socket.socket(socket.AF_UNIX))
        listener.bind(str(endpoint))
        listener.listen()
        listener.settimeout(5)
        guest = ["--window", "window-1"]
        ticket = home / "pass"
        ticket.write_text("test-only")
        own = [*guest, "--pass-file", ticket]
        servers = {
            "accounts": own, "app": own, "boards": own, "calendars": [],
            "location": [], "memories": ["--agent", "test", *guest],
            "msgvault": guest, "ssh": [],
        }
        procs = {}
        catalogs = {}
        start = time.perf_counter()
        for name, args in servers.items():
            proc = stack.enter_context(subprocess.Popen(
                [binary, "mcp", name, "--socket", endpoint, *args],
                cwd=home, env={"HOME": str(home), "XDG_RUNTIME_DIR": str(home)},
                stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True))
            procs[name] = proc
            send(proc, "initialize", 1, protocolVersion="2025-06-18")
        for name, proc in procs.items():
            info = receive(proc, 1)
            send(proc, "notifications/initialized")
            send(proc, "tools/list", 2)
            tools = receive(proc, 2)["tools"]
            assert tools, name
            catalogs[name] = info, tools
        ready = time.perf_counter()
        samples = [memory(proc) for proc in procs.values()]

        app = procs["app"]
        before = time.perf_counter()
        send(app, "tools/call", 3, name="look", arguments={})
        with listener.accept()[0] as peer:
            peer.settimeout(5)
            with peer.makefile("r") as stream:
                request = json.loads(stream.readline())
                assert request == {"by": "window-1", "tool": "look", "args": {}, "pass": "test-only"}
            peer.sendall(b'{"text":"ok"}\n')
        response = receive(app, 3)
        assert response["content"][0]["text"] == "ok"
        end = time.perf_counter()
        for proc in procs.values():
            proc.stdin.close()
            proc.wait(timeout=5)
            assert proc.returncode == 0
        print(binary.name, f"{len(procs)} servers",
              f"{sum(len(tools) for _, tools in catalogs.values())} tools",
              *(f"{key} {sum(m[key] for m in samples)/1024:.2f} MiB"
                for key in ("Pss", "Pss_Anon")),
              f"discovery {(ready-start)*1000:.2f} ms, look {(end-before)*1000:.2f} ms")
        return catalogs


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path, nargs="+")
    binaries = parser.parse_args().binary
    expected = run(binaries[0].resolve())
    for other in binaries[1:]:
        actual = run(other.resolve())
        for server, catalog in expected.items():
            assert actual[server] == catalog, f"{server} metadata or tool schemas differ"
