"""Exercise Sonarr and Radarr's real download client tests in disposable profiles."""
import json
import os
from pathlib import Path
import secrets
import socket
import subprocess
import tempfile
import time
import urllib.error
import urllib.request


def validate(name, category_field):
    executable = Path(os.environ[name.upper() + "_BIN"]).resolve(strict=True)
    key = secrets.token_hex(16)
    with socket.socket() as listener:
        listener.bind(("127.0.0.1", 0))
        port = listener.getsockname()[1]

    def api(route, body=None):
        request = urllib.request.Request(
            f"http://127.0.0.1:{port}/api/v3/{route}",
            data=json.dumps(body).encode() if body is not None else None,
            headers={"X-Api-Key": key, "Content-Type": "application/json"},
        )
        try:
            with urllib.request.urlopen(request, timeout=30) as response:
                return json.loads(response.read() or b"{}")
        except urllib.error.HTTPError as error:
            problems = json.loads(error.read())
            raise RuntimeError([p.get("errorMessage") for p in problems]) from None

    with tempfile.TemporaryDirectory() as folder:
        Path(folder, "config.xml").write_text(
            f"<Config><BindAddress>127.0.0.1</BindAddress><Port>{port}</Port>"
            f"<ApiKey>{key}</ApiKey><LaunchBrowser>False</LaunchBrowser></Config>"
        )
        proc = subprocess.Popen(
            [executable, "-nobrowser", f"-data={folder}"],
            cwd=folder, stdout=subprocess.DEVNULL, stderr=subprocess.STDOUT,
            env={k: os.environ[k] for k in ("HOME", "PATH", "TMPDIR") if k in os.environ},
        )
        try:
            for _ in range(150):
                if proc.poll() is not None:
                    raise RuntimeError(f"{name} exited during launch")
                try:
                    version = api("system/status")["version"]
                    break
                except urllib.error.URLError:
                    time.sleep(0.2)
            else:
                raise RuntimeError(f"{name} never started")
            schema = next(c for c in api("downloadclient/schema")
                          if c["implementation"].lower() == "qbittorrent")
            schema.update(name="Riptide", enable=True)
            values = dict(host="127.0.0.1", port=int(os.environ["RIPTIDE_API_PORT"]),
                          username="admin", password=os.environ["RIPTIDE_API_PASSWORD"],
                          useSsl=False)
            values[category_field] = name.lower()
            for field in schema["fields"]:
                if field["name"] in values:
                    field["value"] = values.pop(field["name"])
            if values:
                raise RuntimeError(f"Missing fields in {name}: {list(values)}")
            api("downloadclient/test", schema)
            print(f"{name} {version} passed", flush=True)
        finally:
            proc.terminate()
            try:
                proc.wait(timeout=8)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait()


if __name__ == "__main__":
    validate("Sonarr", "tvCategory")
    validate("Radarr", "movieCategory")
