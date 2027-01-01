"""A streaming OpenAI-compatible loopback fixture. Only the driver can continue an answer."""
from functools import partial
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import queue
import select
import socket
import threading
import time
from typing import Any, Protocol


class StreamTurn(Protocol):
    body: dict[str, Any]

    def text(self, text: str) -> int: ...
    def tool(self, callid: str) -> None: ...
    def finish(self) -> None: ...
    def still_open(self) -> bool: ...
    def cancelled(self, timeout: float = 5) -> bool: ...


def matches_prompt(message, prompt_id):
    if message.get("role") != "user":
        return False
    content = message.get("content")
    if isinstance(content, str):
        return prompt_id in content.split()
    return isinstance(content, list) and any(
        part.get("type") in ("text", "input_text") and prompt_id in part["text"].split()
        for part in content
    )


class Turn:
    def __init__(self, handler: "Handler", body: dict[str, Any]):
        self.http = handler
        self.body = body
        self.released = threading.Event()

    def send(self, obj):
        self.http.wfile.write(b'data: ' + json.dumps(obj, separators=(',', ':')).encode() + b'\r\n\r\n')
        self.http.wfile.flush()

    def text(self, text: str) -> int:
        when = time.monotonic_ns()
        self.send({"choices": [{"delta": {"content": text}}]})
        return when

    def tool(self, callid: str) -> None:
        self.send({"choices": [{"delta": {"tool_calls": [{"index": 0, "id": callid, "type": "function",
                  "function": {"name": "read_file", "arguments": json.dumps({"path": "fixture.txt"})}}]}}]})
        self.finish("tool_calls")

    def finish(self, reason: str = "stop") -> None:
        self.send({"choices": [{"finish_reason": reason, "delta": {}}]})
        self.http.wfile.write(b'data: [DONE]\r\n\r\n')
        self.http.wfile.flush()
        self.released.set()

    def still_open(self) -> bool:
        conn = self.http.connection
        # The handler only reads again after the gate is released. An EOF
        # here means the consumer abandoned the stream before our proof.
        return not self.released.is_set() and not select.select([conn], [], [], 0)[0]

    def cancelled(self, timeout: float = 5) -> bool:
        self.http.connection.settimeout(timeout)
        try:
            return self.http.connection.recv(1) == b""
        except ConnectionResetError:
            return True
        finally:
            self.released.set()


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def __init__(self, request, client_address, server, *, turns: queue.Queue[StreamTurn]):
        self.turns = turns
        super().__init__(request, client_address, server)

    def log_message(self, format: str, *args: object) -> None:
        pass

    def reply(self, obj):
        body = json.dumps(obj).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Connection", "close")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        if self.path != "/v1/models": return self.send_error(404)
        self.reply({"data": [{"id": "fixture-model"}]})

    def do_POST(self):
        if self.path != "/v1/chat/completions": return self.send_error(404)
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        if body.get("model") != "fixture-model": return self.send_error(400)
        if body.get("stream") is not True:
            if body.get("max_tokens") != 1: return self.send_error(400)
            self.reply({"choices": [{"message": {"content": "ok"}}]})
            return
        self.connection.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.send_header("Connection", "close")
        self.end_headers()
        turn = Turn(self, body)
        self.turns.put(turn)
        if not turn.released.wait(timeout=180):
            self.close_connection = True


class Provider:
    def __init__(self, transport):
        self.transport = transport
        self.turns: queue.Queue[StreamTurn] = queue.Queue()
        if transport == "websocket":
            import responses
            self.backend = responses.server(self.turns)
        else:
            self.backend = ThreadingHTTPServer(("127.0.0.1", 0), partial(Handler, turns=self.turns))
        self.server_port = self.backend.socket.getsockname()[1]
        self.url = f'http://127.0.0.1:{self.server_port}/v1'
        threading.Thread(target=self.backend.serve_forever, daemon=True).start()

    def close(self):
        self.backend.shutdown()
        if isinstance(self.backend, ThreadingHTTPServer):
            self.backend.server_close()

    def take(self, prompt_id: str, callid: str | None = None, timeout: float = 15) -> StreamTurn:
        turn = self.turns.get(timeout=timeout)
        body = turn.body
        responses = self.transport == "websocket"
        flat_create = responses and body.get("type") == "response.create"
        streaming = "stream" not in body if flat_create else body.get("stream") is True
        if body.get("model") != "fixture-model" or not streaming:
            raise RuntimeError("wrong model or stream mode")
        tools = body.get("tools", [])
        if not any((t if responses else t.get("function", {})).get("name") == "read_file" for t in tools):
            raise RuntimeError("read_file was not offered by real helper")
        messages = body["input" if responses else "messages"]
        if not callid:
            if not messages or not matches_prompt(messages[-1], prompt_id):
                raise RuntimeError("stale or unexpected user prompt")
            return turn

        # A continuation can carry only the tool result, identified by call ID.
        last = messages[-1]
        if responses:
            valid = last.get("type") == "function_call_output" and last.get("call_id") == callid
            content = last.get("output")
        else:
            valid = last.get("role") == "tool" and last.get("tool_call_id") == callid
            content = last.get("content")
        if not valid or "synthetic read result" not in str(content):
            raise RuntimeError(f"Did not receive approved fixture read for {callid}")
        return turn
