"""Count PTY bytes from a live response while an older page stays visible."""

import os
import tempfile

from compare import LM, Terminal, profile
from stream import provider, read_report


def measure(binary=LM):
    with tempfile.TemporaryDirectory() as root, provider("lumen", 7) as (server, port, script):
        _, env = profile("lm", root)
        env.update(OPENAI_BASE_URL=f"http://127.0.0.1:{port}/v1", OPENAI_MODEL="gpt-5.4")
        term = Terminal([str(binary), "--chat"], env)
        try:
            term.read(b"Ask L")
            for i, (prompt, first, tail) in enumerate(script, 1):
                os.write(term.fd, b"\033[200~" + prompt.encode() + b"\033[201~\r")
                term.read(first.encode())
                if i == len(script):
                    # Keep a draft so completion cannot change the placeholder.
                    os.write(term.fd, b"next\033[5~")
                    term.read(b"History")
                    term.read(timeout=.05)
                server.stdin.write(b"R")
                server.stdin.flush()
                if i < len(script):
                    term.read(tail.encode())
                    term.read(timeout=.05)
                else:
                    hidden = term.read(timeout=.25)
                server.stdin.write(b"S")
                server.stdin.flush()
                if read_report(server)["turn"] != i:
                    raise ValueError("wrong turn")
                if i < len(script):
                    continue
                os.write(term.fd, b"\033[F")
                term.read(tail.encode())
                return hidden
        finally:
            term.close()


if __name__ == "__main__":
    size = measure()
    print(f"{size} bytes during a hidden reply and completion")
    if size:
        raise SystemExit("unexpected history redraw")
