"""Single trusted inspector peer. Only run in a separate, trusted --no-user app."""
import json
import os
import socket
import sys


def publish(**state):
    print(json.dumps(state), flush=True)


def serve(conn):
    reader = conn.makefile("rb")

    def request(review, **fields):
        conn.sendall((json.dumps(dict(review=review, **fields)) + "\n").encode())
        return json.loads(reader.readline(65536))

    sheet = {}
    preview = {}
    screen = 1
    publish(screen=screen, status="Connected · pick a control, then read the selection.")
    for line in sys.stdin:
        msg = json.loads(line)["message"]
        if not isinstance(msg, dict) or msg.get("screen") != screen:
            continue
        op = msg.get("op")
        status = ""
        if preview:
            if op not in ("approve", "reject"):
                continue
            result = request(op, token=preview["token"])
            preview = {}
            if not result.get("ok"):
                status = "Review closed · " + str(result.get("error"))
            elif op == "approve":
                status = "Written · pick again after reload to verify."
            else:
                status = "Rejected · nothing written."
            sheet = request("properties")
        elif op == "read":
            sheet = request("properties")
        else:
            choice = next((c for c in sheet.get("choices", []) if c["property"] == op), None)
            if not choice:
                continue
            result = request("preview_property", revision=sheet["revision"],
                             generation=sheet["generation"], property=op, undo=choice["undo"])
            if result.get("ok"):
                preview = result
            else:
                status = "Preview unavailable · read the selection again."
                sheet = {}
        screen += 1
        # Neither the token nor a general request interface crosses into Luau.
        publish(screen=screen, status=status or sheet.get("error") or "",
                sheet=sheet, preview={k: v for k, v in preview.items() if k != "token"} or None)


def main():
    path = os.environ["INSPECTOR_SOCKET"]
    os.umask(0o077)
    with socket.socket(socket.AF_UNIX) as listener:
        listener.bind(path)
        os.chmod(path, 0o600)
        listener.listen(1)
        publish(status="Ready · open the app with the review socket.")
        conn, _ = listener.accept()
        with conn:
            serve(conn)


if __name__ == "__main__":
    try:
        main()
    except (OSError, KeyError, ValueError):
        publish(status="Disconnected · restart with a fresh private socket.")
