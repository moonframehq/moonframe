"""Stage the x64 runtime and exercise Simple's trusted helper before archiving."""

from concurrent.futures import ThreadPoolExecutor
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time
import uuid

# Imports of the pinned sheprd-acp.exe. Moonframe itself links the CRT statically.
RUNTIME = ("msvcp140.dll", "vcruntime140.dll", "vcruntime140_1.dll")


def stage_runtime(bundle):
    # Use only the redistributable set, never PATH or System32.
    root = os.environ.get("VCToolsRedistDir")
    if root:
        roots = [Path(root)]
    else:
        studio = Path(os.environ["ProgramFiles"]) / "Microsoft Visual Studio"
        roots = sorted(studio.glob("*/*/VC/Redist/MSVC/*"), reverse=True)
    for root in roots:
        for folder in root.glob("x64/Microsoft.VC*.CRT"):
            if all((folder / name).is_file() for name in RUNTIME):
                for name in RUNTIME:
                    shutil.copyfile(folder / name, bundle / name)
                return
    raise ValueError("Set VCToolsRedistDir to the MSVC redistributable folder containing x64")


def agent():
    """Offline ACP fixture. Only answer when the prompt came through the helper."""
    for line in sys.stdin.buffer:
        request = json.loads(line)
        method = request.get("method")
        if method == "initialize":
            result = {"protocolVersion": 1, "agentCapabilities": {}, "authMethods": []}
        elif method == "session/new":
            result = {"sessionId": "probe"}
            Path("ready").touch()
        elif method == "session/prompt":
            if not any(part.get("text") == "ping" for part in request["params"]["prompt"]):
                raise ValueError("unexpected fixture prompt")
            update = {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "pong"}}
            print(json.dumps({"jsonrpc": "2.0", "method": "session/update",
                              "params": {"sessionId": "probe", "update": update}}), flush=True)
            result = {"stopReason": "end_turn"}
        else:
            continue
        print(json.dumps({"jsonrpc": "2.0", "id": request["id"], "result": result}), flush=True)


def send(stream, message):
    payload = json.dumps(message).encode()
    stream.write(len(payload).to_bytes(4, "little") + payload)
    stream.flush()


def receive(stream):
    length = int.from_bytes(stream.read(4), "little")
    if not 0 < length <= 16 * 1024 * 1024:
        raise ValueError("missing or invalid chat frame")
    return json.loads(stream.read(length))


def exchange(peer, reconnect):
    # Match moonframe-chat/src/link.rs. The relay uses Sheprd's same-user pipe client.
    send(peer.stdin, {"type": "hello", "version": 1, "revision": 8, "client": "gui"})
    welcome = receive(peer.stdout)
    if welcome["type"] != "welcome" or welcome["version"] != 1:
        raise ValueError("incompatible chat handshake")
    snapshot = receive(peer.stdout)["transcript"]
    if reconnect:
        if not any(entry["kind"].get("type") == "agent" and entry["kind"].get("text") == "pong"
                   for entry in snapshot["entries"]):
            raise ValueError("lost the reply after reattaching")
        return
    send(peer.stdin, {"type": "command", "id": str(uuid.uuid4()),
                      "command": {"command": "prompt", "text": "ping"}})
    while True:
        event = receive(peer.stdout)
        if event.get("rejected"):
            raise ValueError("chat rejected the probe")
        change = event.get("change", {})
        kind = change.get("entry", {}).get("kind", {})
        if kind.get("type") == "agent" and kind.get("text") == "pong":
            return


def probe(program, home):
    endpoint = uuid.uuid4().hex
    env = {key: os.environ[key] for key in ("SystemRoot", "WINDIR", "ComSpec", "PATHEXT") if key in os.environ}
    env.update(HOME=str(home), USERPROFILE=str(home), TEMP=str(home), TMP=str(home),
               APPDATA=str(home / "roaming"), LOCALAPPDATA=str(home / "local"),
               XDG_STATE_HOME=str(home / "state"), XDG_CONFIG_HOME=str(home / "config"),
               XDG_CACHE_HOME=str(home / "cache"), SHEPRD_PROVIDER_PROFILE="simple",
               PATH=str(Path(env.get("SystemRoot", "/")) / "System32"))
    opts = dict(env=env, cwd=home, creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0))
    inventory = subprocess.check_output([program, "agents", "--json"], timeout=15, **opts)
    if not isinstance(json.loads(inventory)["agents"], list):
        raise ValueError("missing agent inventory")
    args = [program, "--headless", "--cwd", home, "--no-gateway", "--name", "Probe", "--",
            sys.executable, "-I", "-B", Path(__file__).resolve(), "--agent"]
    launch = dict(opts, env=dict(env, HERDR_ACP_ENDPOINT=endpoint))
    with subprocess.Popen(args, **launch, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL) as chat:
        try:
            deadline = time.monotonic() + 20
            while not (home / "ready").exists():
                if chat.poll() is not None or time.monotonic() >= deadline:
                    raise ValueError("chat did not start its ACP session")
                time.sleep(0.05)
            with ThreadPoolExecutor(max_workers=1) as worker:
                for reconnect in (False, True):
                    with subprocess.Popen([program, "connect", endpoint], **opts,
                                          stdin=subprocess.PIPE, stdout=subprocess.PIPE) as peer:
                        try:
                            worker.submit(exchange, peer, reconnect).result(timeout=15)
                        finally:
                            peer.kill()
        finally:
            try:
                if os.name == "nt" and chat.poll() is None:
                    # The fixture also holds its working directory open.
                    kill = Path(env["SystemRoot"]) / "System32/taskkill.exe"
                    subprocess.run([kill, "/F", "/T", "/PID", str(chat.pid)],
                                   stdout=subprocess.DEVNULL, timeout=10, check=False)
            finally:
                chat.kill()


def package(bundle):
    program = bundle / "sheprd-acp.exe"
    if not (bundle / "bundle/app/providers/chat/provider.toml").is_file():
        raise ValueError("missing Simple chat provider")
    if not program.is_file() or program.is_symlink():
        raise ValueError("missing embedded sheprd-acp.exe")
    stage_runtime(bundle)
    with tempfile.TemporaryDirectory(prefix="Simple chat ") as tmp:
        probe(program.resolve(), Path(tmp).resolve())


if __name__ == "__main__":
    if sys.argv[1:] == ["--agent"]:
        agent()
    else:
        package(Path(sys.argv[1]))
