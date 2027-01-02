"""Prepare a real fx session before measuring its resume time."""
from http.server import BaseHTTPRequestHandler, HTTPServer
import json
import os
from pathlib import Path
from threading import Thread

from compare import Terminal, configure_fx


def prepare(command, env, entries):
    class Replies(BaseHTTPRequestHandler):
        def do_POST(self):
            body = self.rfile.read(int(self.headers["Content-Length"]))
            prompt, answer = next(turns)
            if prompt.encode() not in body:
                raise ValueError("missing expected user message")
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.end_headers()
            message = dict(id="msg_"+prompt[:9], role="assistant", type="message",
                           content=[dict(type="output_text", text=answer, annotations=[])], status="completed")
            result = dict(id="resp_"+prompt[:9], model="gpt-5.4", status="completed", output=[message])
            for seq, (kind, data) in enumerate((
                ("response.created", dict(response=dict(result, status="in_progress", output=[]))),
                ("response.output_item.added", dict(output_index=0, item=dict(message, content=[]))),
                ("response.output_text.delta", dict(output_index=0, content_index=0, item_id=message["id"], delta=answer)),
                ("response.output_item.done", dict(output_index=0, item=message)),
                ("response.completed", dict(response=result)),
            )):
                payload = json.dumps(dict(type=kind, sequence_number=seq, **data))
                self.wfile.write(f"event: {kind}\ndata: {payload}\n\n".encode())

        def log_message(self, *args):
            pass

    pairs = [(text, entries[i+1][1]) for i, (_, text) in enumerate(entries) if i % 2 == 0]
    turns = iter(pairs)
    with HTTPServer(("127.0.0.1", 0), Replies) as server:
        configure_fx(env["HOME"], env, f"http://127.0.0.1:{server.server_port}/v1")
        worker = Thread(target=server.serve_forever, daemon=True)
        worker.start()
        term = Terminal(command, env)
        try:
            term.read(b"gpt-5.4")
            for prompt, answer in pairs:
                os.write(term.fd, b"\033[200~" + prompt.encode() + b"\033[201~")
                term.read(prompt[-8:].encode())
                os.write(term.fd, b"\r")
                term.read(answer[-16:].encode())
                term.read(timeout=.04)
        finally:
            term.close()
            server.shutdown()
            worker.join()
    return next(Path(env["HOME"], ".fx/sessions/v2").glob("*/log.jsonl")).parent.name
