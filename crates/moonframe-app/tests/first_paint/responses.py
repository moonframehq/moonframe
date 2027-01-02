"""Loopback Responses over RFC 6455, with no HTTP inference endpoint."""
import json
from queue import Queue
import threading
import time
from typing import Any

from websockets.exceptions import ConnectionClosed
from websockets.protocol import State
from websockets.sync.server import ServerConnection, serve

from fixture import StreamTurn


class ResponsesTurn:
    def __init__(self, ws: ServerConnection, body: dict[str, Any]):
        self.ws = ws
        self.body = body
        self.released = threading.Event()

    def send(self, kind, **fields):
        self.ws.send(json.dumps({"type": f"response.{kind}", **fields}))

    def text(self, text: str) -> int:
        when = time.monotonic_ns()
        self.send("output_text.delta", output_index=0, content_index=0, delta=text)
        return when

    def tool(self, callid: str) -> None:
        item = dict(type="function_call", id="fc_" + callid, name="read_file", call_id=callid, arguments="")
        index = dict(output_index=1, item_id=item["id"])
        self.send("output_item.added", output_index=1, item=item)
        for fragment in ['{"path":', '"fixture.txt"}']:
            item["arguments"] += fragment
            self.send("function_call_arguments.delta", **index, delta=fragment)
        self.send("function_call_arguments.done", **index, arguments=item["arguments"])
        self.send("output_item.done", output_index=1, item=item)
        self.finish([item])

    def finish(self, output: list[dict[str, str]] | None = None) -> None:
        self.send("completed", response=dict(status="completed", output=output or [],
                  usage=dict(input_tokens=4, output_tokens=2)))
        self.released.set()

    def still_open(self) -> bool:
        return not self.released.is_set() and self.ws.state == State.OPEN

    def cancelled(self, timeout: float = 5) -> bool:
        # No close initiated here. The helper must abandon the incomplete
        # response without waiting for the server to send its next event.
        try:
            self.ws.recv(timeout=timeout)
            return False
        except ConnectionClosed:
            return True
        finally:
            self.released.set()


def server(turns: Queue[StreamTurn]):
    def discovery(ws, request):
        if request.path == "/v1/models":
            reply = ws.respond(200, json.dumps({"data": [{"id": "fixture-model"}]}))
            del reply.headers["Content-Type"]
            reply.headers["Content-Type"] = "application/json"
            return reply
        if request.path != "/v1/responses":
            return ws.respond(404, "unknown route")
        return None

    def handle(ws: ServerConnection) -> None:
        try:
            while True:
                message = json.loads(ws.recv())
                if message.get("type") != "response.create":
                    raise ValueError("expected response.create")
                # Current helpers send a flat create event. Older ones wrap the body.
                turn = ResponsesTurn(ws, message.get("response", message))
                turns.put(turn)
                if not turn.released.wait(timeout=180):
                    return
        except ConnectionClosed:
            return

    return serve(handle, "127.0.0.1", 0, process_request=discovery,
                 compression=None, ping_interval=None, close_timeout=2)
