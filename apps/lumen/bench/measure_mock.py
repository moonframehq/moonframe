"""Time a gated loopback exchange without a TUI. The server starts before timing."""

import argparse
import csv
import json
import math
import socket
import statistics
import sys
import time

from stream import MODEL, provider, read_report


def request_bytes(history, padding):
    body = json.dumps({"model": MODEL, "stream": True, "input": history,
                       "instructions": "x" * padding}, separators=(",", ":")).encode()
    head = f"POST /v1/responses HTTP/1.0\r\nContent-Length: {len(body)}\r\n\r\n"
    return head.encode() + body


def measure(server, port, script, padding):
    history = []
    for i, (prompt, first, tail) in enumerate(script, 1):
        history.append(dict(role="user", content=prompt))
        request = request_bytes(history, padding)
        start = time.perf_counter_ns()
        with socket.socket() as sock:
            sock.settimeout(5)
            sock.connect(("127.0.0.1", port))
            sock.sendall(request)
            data = bytearray()
            while first.encode() not in data:
                chunk = sock.recv(16384)
                if not chunk:
                    raise EOFError("reply ended before first marker")
                data.extend(chunk)
            shown = time.perf_counter_ns()
            if tail.encode() in data:
                raise ValueError("premature tail")
            server.stdin.write(b"R")
            server.stdin.flush()
            while chunk := sock.recv(16384):
                data.extend(chunk)
            done = time.perf_counter_ns()
        if tail.encode() not in data:
            raise ValueError("missing tail")
        events = [json.loads(line[6:]) for line in data.splitlines() if line.startswith(b"data: ")]
        if events[-1]["type"] != "response.completed":
            raise ValueError("missing completion")
        history.append(dict(role="assistant", content="".join(e["delta"] for e in events if "delta" in e)))
        server.stdin.write(b"S")
        server.stdin.flush()
        if read_report(server)["turn"] != i:
            raise ValueError("server and driver disagree")
        yield len(request), (shown-start)/1000, (done-start)/1000


def benchmark(rounds, factory=provider):
    # One fresh process for each three-turn chat, as in stream.py.
    for n in range(rounds):
        for padding in (0, 56000):
            with factory("lm", 3) as session:
                for i, result in enumerate(measure(*session, padding), 1):
                    yield n, padding, i, *result


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--rounds", type=int, default=50)
    args = parser.parse_args()
    rows = list(benchmark(args.rounds))
    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(["round", "padding", "turn", "request_bytes", "first_us", "full_us"])
    writer.writerows(rows)
    for padding in (0, 56000):
        for i, label in ((4, "first"), (5, "full")):
            times = sorted(r[i] for r in rows if r[1] == padding)
            print(padding, label, "µs median/p95", round(statistics.median(times), 2),
                  round(times[math.ceil(.95*len(times))-1], 2), file=sys.stderr)
