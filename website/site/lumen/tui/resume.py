"""Open identical numbered text in local fixtures. fx history is prepared with scripted loopback replies."""

import base64
import csv
import hashlib
import json
import os
from pathlib import Path
import re
import select
import subprocess
import sys
import tempfile
import time
from uuid import UUID

from compare import APPS, Terminal, profile

SESSION = "019ac060-1111-7123-babc-111122223333"
STAMP = "2026-03-01T12:00:00.000Z"
MILLIS = 1772366400000


def line(n):
    return f"row{n:06d} " + hashlib.sha256(str(n).encode()).hexdigest()[:52]


def messages(count):
    for first in range(0, count, 100):
        yield "user", line(first)
        yield "assistant", "\n".join(line(i) for i in range(first + 1, first + 100))


def write(path, rows):
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("w") as out:
        for row in rows:
            print(json.dumps(row), file=out)


def pi(home, entries):
    yield dict(type="session", id=SESSION, version=3, timestamp=STAMP, cwd=str(home))
    parent = None
    for i, (role, text) in enumerate(entries):
        message = dict(role=role, content=[dict(type="text", text=text)], timestamp=MILLIS+i)
        if role == "assistant":
            message.update(api="openai-responses", provider="openai", model="gpt-5.4",
                           stopReason="stop", usage=dict(input=1, output=1, cacheRead=0,
                           cacheWrite=0, totalTokens=2, cost=dict(input=0, output=0,
                           cacheRead=0, cacheWrite=0, total=0)))
        key = f"{i:08x}"
        yield dict(type="message", timestamp=STAMP, id=key, parentId=parent, message=message)
        parent = key


def claude(home, entries):
    parent = None
    for i, (role, text) in enumerate(entries):
        key = str(UUID(int=i+1, version=4))
        message = dict(role=role, content=[dict(type="text", text=text)])
        if role == "assistant":
            message.update(id=f"msg_{i}", type="message", model="claude-sonnet-4-6",
                           stop_reason="end_turn", usage=dict(input_tokens=1, output_tokens=1))
        yield dict(type=role, uuid=key, parentUuid=parent, isSidechain=False, userType="external",
                   cwd=str(home), sessionId=SESSION, timestamp=STAMP, version="2.1.358", message=message)
        parent = key


def codex(home, entries):
    yield dict(type="session_meta", timestamp=STAMP, payload=dict(
        id=SESSION, timestamp=STAMP, cwd=str(home), originator="codex_cli_rs", cli_version="0.180.0",
        source="cli", model_provider="mock"))
    for role, text in entries:
        user = role == "user"
        yield dict(type="response_item", timestamp=STAMP, payload=dict(
            type="message", role=role, content=[dict(type="input_text" if user else "output_text", text=text)]))
        yield dict(type="event_msg", timestamp=STAMP, payload=dict(
            type="user_message" if user else "agent_message", message=text, images=[], local_images=[]))


def opencode(home, entries, command, env):
    session = "ses_12345678901234567890123456"
    tokens = dict(input=0, output=0, reasoning=0, cache=dict(read=0, write=0))
    info = dict(id=session, projectID="global", cost=0, tokens=tokens, title="History",
                time=dict(created=MILLIS, updated=MILLIS), location=dict(directory=str(home)))
    items = []
    for i, (role, text) in enumerate(entries):
        item = dict(id=f"msg_{i:026d}", time=dict(created=MILLIS+i), type=role)
        if role == "user":
            item.update(text=text)
        else:
            item.update(agent="build", model=dict(providerID="openai", id="gpt-5.4"),
                        content=[dict(type="text", text=text)], finish="stop")
            item["time"]["completed"] = MILLIS+i
        items.append(item)
    path = home / "import.json"
    path.write_text(json.dumps(dict(info=info, messages=items)))
    result = subprocess.run([*command, "session", "import", str(path)], cwd=home, env=env,
                            capture_output=True, check=True, timeout=15)
    return re.search(rb"ses_\w+", result.stdout + result.stderr)[0].decode()


def copilot(home, entries):
    start = dict(sessionId=SESSION, version=1, producer="copilot-agent", copilotVersion="1.0.129",
                 startTime=STAMP, selectedModel="gpt-5.4", context=dict(cwd=str(home)))
    parent = str(UUID(int=1, version=4))
    yield dict(type="session.start", id=parent, parentId=None, timestamp=STAMP, data=start)
    for n, (role, text) in enumerate(entries, 2):
        key = str(UUID(int=n, version=4))
        yield dict(type=role + ".message", id=key, parentId=parent, timestamp=STAMP,
                   data=dict(content=text, messageId=key))
        parent = key


def setup(app, root, count):
    command, env = profile(app, root)
    home = Path(root)
    entries = list(messages(count))
    if app == "lm":
        path = home / "history.txt"
        path.write_text("\n".join(text for _, text in entries) + "\n")
        command += ["--history", str(path)]
    elif app in ("pi", "pi-bolt"):
        path = home / "session.jsonl"
        write(path, pi(home, entries))
        command += ["--session", str(path)]
    elif app == "fx":
        from fx_history import prepare
        command += ["session", "resume", prepare(command, env, entries)]
    elif app == "copilot":
        folder = home / ".copilot/session-state" / SESSION
        write(folder / "events.jsonl", copilot(home, entries))
        (folder / "workspace.yaml").write_text(
            f"id: {SESSION}\ncwd: {home}\ncreated_at: {STAMP}\nupdated_at: {STAMP}\n")
        command += ["--resume", SESSION]
    elif app == "claude":
        project = re.sub("[^a-zA-Z0-9]", "-", root)
        write(home / ".claude/projects" / project / f"{SESSION}.jsonl", claude(home, entries))
        command += ["--resume", SESSION]
    elif app == "codex":
        path = home / ".codex/sessions/2026/03/01" / f"rollout-2026-03-01T12-00-00-{SESSION}.jsonl"
        write(path, codex(home, entries))
        command += ["resume", SESSION]
    elif app == "opencode":
        command += ["--session", opencode(home, entries, command, env)]
    else:
        raise ValueError(app)
    return command, env


# Decode after timing so emulator speed never enters a measurement. Use the
# final contiguous run of transcript rows, ignoring chrome and sticky headers.
DECODE = r"""
const {Terminal} = require('@xterm/headless');
const fs = require('node:fs');
const {lines, frames} = JSON.parse(fs.readFileSync(0, 'utf8'));
const term = new Terminal({cols:92, rows:30, allowProposedApi:true});
function view() {
  const buf = term.buffer.active;
  const runs = [];
  let run = [];
  for (let i=0; i<term.rows; i++) {
    const text = buf.getLine(buf.viewportY+i).translateToString(true);
    const id = text.match(/row(\d{6}) /);
    if (!id || !text.includes(lines[+id[1]])) { run = []; continue; }
    const n = Number(id[1]);
    if (!run.length || n !== run.at(-1)+1) { run = []; runs.push(run); }
    run.push(n);
  }
  return runs.sort((a,b) => b.length-a.length)[0] || [];
}
(async () => {
  const result = [];
  for (const frame of frames) {
    const updates = [];
    for (const [ms, bytes] of frame) {
      await new Promise(done => term.write(Buffer.from(bytes, 'base64'), done));
      updates.push([ms,view()]);
    }
    const rows = view();
    let first = updates.length-1;
    while (first>0 && String(updates[first-1][1])===String(rows)) first--;
    result.push([updates[first]?.[0] ?? null, rows[0], rows.at(-1)]);
  }
  console.log(JSON.stringify(result));
  term.dispose();
})();
"""


def capture(term, start, tail=None):
    deadline = start + (8 if tail else 0.12)
    chunks = []
    startup = bytearray()
    while (left := deadline - time.perf_counter()) > 0:
        if not select.select([term.fd], [], [], left)[0]:
            break
        data = os.read(term.fd, 65536)
        now = time.perf_counter()
        if not data:
            raise EOFError("terminal closed")
        chunks.append(((now - start) * 1000, data))
        if b"\x1b[6n" in data:
            os.write(term.fd, b"\x1b[1;1R")
        if b"\x1b[c" in data:
            os.write(term.fd, b"\x1b[?1;2c")
        if tail:
            startup.extend(data)
            if tail in startup:
                deadline = now + .5
                tail = None
    if tail:
        raise TimeoutError("no final row")
    return chunks


def trial(app, count, steps):
    with tempfile.TemporaryDirectory(dir=Path.home()) as root:
        term = Terminal(*setup(app, root, count))
        try:
            frames = [capture(term, term.start, line(count - 1)[-32:].encode())]
            rss = term.memory()
            for key in [b"\033[5~"] * steps + [b"\033[6~"] * steps:
                start = time.perf_counter()
                os.write(term.fd, key)
                frames.append(capture(term, start))
        finally:
            term.close()
    payload = dict(lines=[line(i) for i in range(count)], frames=[
        [[ms, base64.b64encode(data).decode()] for ms, data in frame] for frame in frames])
    result = subprocess.check_output(["node", "-e", DECODE], input=json.dumps(payload).encode(),
                                     cwd=Path(__file__).resolve().parent, timeout=30)
    return rss, json.loads(result)


def validate(view, count, steps):
    if len(view) != 2 * steps + 1 or view[0][2] != count - 1 or view[-1][2] != count - 1:
        raise ValueError(f"did not open and return to the tail: {view}")
    # Some terminals leave paging to the emulator. Only accept a missing
    # timing when every key left the verified final page unchanged.
    if all(row == [None, *view[0][1:]] for row in view[1:]):
        view = view[:1]
    for i, (ms, first, last) in enumerate(view):
        if ms is None or first is None or last - first + 1 < 8:
            raise ValueError(f"missing or incomplete page {i}: {view}")
        if i and (first - view[i-1][1]) * (-1 if i <= steps else 1) <= 0:
            raise ValueError(f"wrong direction on page {i}: {view}")


if __name__ == "__main__":
    count, steps = 10000, 8
    writer = csv.writer(sys.stdout, lineterminator="\n")
    writer.writerow(["round", "app", "rss_mib", "step", "action", "ms", "first", "last"])
    for n in range(len(APPS)):
        for app in APPS[n:] + APPS[:n]:
            print(n, app, file=sys.stderr, flush=True)
            rss, view = trial(app, count, steps)
            validate(view, count, steps)
            for i, (ms, first, last) in enumerate(view):
                action = "open" if i == 0 else "up" if i <= steps else "down"
                writer.writerow([n, app, rss, i, action, ms, first, last])
            sys.stdout.flush()
