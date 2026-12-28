"""Runs on another of the user's computers, and prints what was said in the last
year's chats with agents there. It only reads.

The answer is compressed. Headers start their line, and all that is a chat's
comes after a tab, so nothing in one can pass for a header. Each agent's lines
keep the shape crates/moonframe-past/src/apps reads, with only what that needs:
what tools were asked and answered, and what an agent thought, is never sent.
Without the last line, `end`, the answer is no answer.
"""

import gzip
import json
import os
import sys
import time

SINCE = time.time() - 365 * 24 * 60 * 60
# The longest text of a message, in letters, and line, in bytes.
TEXT = 65536
LINE = 1 << 20
# Compressed, much may be looked through before anything is sent, and one that
# says nothing for long is taken for lost.
OFTEN = 10

out = gzip.GzipFile(fileobj=sys.stdout.buffer, mode="wb", compresslevel=6, mtime=0)
told = time.time()


def alive():
    global told
    if time.time() - told > OFTEN:
        out.flush()
        sys.stdout.buffer.flush()
        told = time.time()


def head(*words):
    out.write((" ".join(str(word) for word in words) + "\n").encode("utf-8"))


def packed(value):
    # One line whatever is in it, with its letters as they are: a search looks
    # for them before it reads the JSON.
    return json.dumps(value, separators=(",", ":"), ensure_ascii=False).encode("utf-8", "replace")


def row(value):
    line = packed(value)
    if len(line) < LINE:
        out.write(b"\t" + line + b"\n")


def clean(text):
    # Half a pair is not text to other readers.
    return text[:TEXT].encode("utf-8", "replace").decode("utf-8")


def some(value, *names):
    """Only what `names` name of `value`."""
    value = value if isinstance(value, dict) else {}
    return {name: value[name] for name in names if name in value}


def texts(content):
    """Only the texts of a message's `content`."""
    if isinstance(content, str):
        return clean(content)
    parts = content if isinstance(content, list) else []
    said = []
    for part in parts:
        if not isinstance(part, dict) or not isinstance(part.get("text"), str):
            continue
        if part.get("type", "text") in ("text", "input_text", "output_text"):
            said.append({"type": "text", "text": clean(part["text"])})
    return said


def claude(line):
    kept = some(line, "aiTitle")
    if line.get("type") in ("user", "assistant") and not line.get("isSidechain"):
        said = texts(some(line.get("message"), "content").get("content"))
        if said:
            kept.update(some(line, "type", "cwd", "isMeta", "isCompactSummary"))
            kept["message"] = {"content": said}
    return kept


def codex(line):
    about = line.get("payload")
    about = about if isinstance(about, dict) else {}
    if line.get("type") == "session_meta":
        kept = some(about, "id", "cwd", "source")
        # A sub-agent's is a table, whatever is in it.
        if isinstance(kept.get("source"), dict):
            kept["source"] = {}
        return {"type": "session_meta", "payload": kept}
    if about.get("type") == "message" and about.get("role") in ("user", "assistant"):
        said = texts(about.get("content"))
        if said:
            return {"payload": {"type": "message", "role": about["role"], "content": said}}
    return {}


def copilot(line):
    about = line.get("data")
    about = about if isinstance(about, dict) else {}
    kind = line.get("type")
    if kind == "session.start":
        kept = some(about, "sessionId")
        kept["context"] = some(about.get("context"), "cwd")
        return {"type": kind, "data": kept}
    if kind in ("user.message", "assistant.message"):
        said = texts(about.get("content"))
        if said:
            return {"type": kind, "data": {"content": said}}
    return {}


def gemini_said(message):
    if isinstance(message, dict) and message.get("type") in ("user", "gemini"):
        said = texts(message.get("content"))
        if said:
            return {"type": message["type"], "content": said}
    return {}


def gemini(line):
    kept = some(line, "sessionId", "kind")
    kept.update(gemini_said(line))
    several = some(line.get("$set"), "messages").get("messages")
    if isinstance(several, list):
        several = [said for said in map(gemini_said, several) if said]
        if several:
            kept["$set"] = {"messages": several}
    return kept


def pi(line):
    kind = line.get("type")
    if kind == "session":
        return some(line, "type", "id", "cwd")
    if kind == "session_info":
        return some(line, "type", "name")
    message = line.get("message")
    if kind == "message" and isinstance(message, dict) and message.get("role") in ("user", "assistant"):
        said = texts(message.get("content"))
        if said:
            return {"type": kind, "message": {"role": message["role"], "content": said}}
    return {}


def files(folder, deep):
    """The files `deep` folders under `folder`, their paths split. No link is followed."""
    try:
        entries = sorted(os.scandir(folder), key=lambda entry: entry.name)
    except (FileNotFoundError, NotADirectoryError):
        return
    for entry in entries:
        if deep and entry.is_dir(follow_symlinks=False):
            for path in files(entry.path, deep - 1):
                yield (entry.name,) + path
        elif not deep and entry.is_file(follow_symlinks=False):
            yield (entry.name,)


def begin(app, folder, path):
    """Says that the file `path` comes, and opens it; None for one not to send."""
    name = "/".join(path)
    whole = os.path.join(folder, *path)
    try:
        name.encode("utf-8")
        at = os.stat(whole).st_mtime
        file = open(whole, "rb") if name.isprintable() and at > SINCE else None
    except (FileNotFoundError, UnicodeEncodeError):
        # Gone since it was listed, or named as no other computer may name one.
        return None
    if file:
        head("file", app, int(at), name)
    return file


def lines(app, folder, deep, named, only, keep):
    """Sends of each file the lines with one of `only`, as `keep` leaves them."""
    for path in files(folder, deep):
        if not named(path[-1]):
            continue
        file = begin(app, folder, path)
        if not file:
            continue
        with file:
            for line in file:
                alive()
                # Most of a log is what tools answered: it is not even parsed.
                if any(word in line for word in only):
                    try:
                        value = json.loads(line)
                    except ValueError:
                        continue
                    value = keep(value) if isinstance(value, dict) else {}
                    if value:
                        row(value)


def gemini_files(folder):
    known = set()
    for path in files(folder, 2):
        if path[1] != "chats" or not path[2].startswith("session-") or not path[2].endswith((".json", ".jsonl")):
            continue
        file = begin("gemini", folder, path)
        if not file:
            continue
        known.add(path[0])
        with file:
            if path[2].endswith(".jsonl"):
                for line in file:
                    alive()
                    try:
                        value = json.loads(line)
                    except ValueError:
                        continue
                    value = gemini(value) if isinstance(value, dict) else {}
                    if value:
                        row(value)
                continue
            try:
                value = json.load(file)
            except ValueError:
                continue
        value = value if isinstance(value, dict) else {}
        said = [one for one in map(gemini_said, value.get("messages") or []) if one]
        # One value, on as many lines as it has messages.
        about = packed(some(value, "sessionId", "kind"))[1:-1]
        out.write(b"\t{" + about + (b"," if about else b"") + b'"messages":[\n')
        said = [packed(one) for one in said]
        said = [line for line in said if len(line) < LINE]
        for index, line in enumerate(said):
            out.write(b"\t" + (b"," if index else b"") + line + b"\n")
        out.write(b"\t]}\n")
        alive()
    # A chat is of no project without this, however old it is.
    for project in sorted(known):
        try:
            with open(os.path.join(folder, project, ".project_root"), "rb") as file:
                root = file.read(4096).split(b"\n")[0].decode("utf-8")
        except (FileNotFoundError, UnicodeDecodeError):
            continue
        head("file", "gemini", int(time.time()), project + "/.project_root")
        out.write(b"\t" + root.encode("utf-8") + b"\n")


def opencode(path):
    if not os.path.isfile(path):
        return
    import sqlite3
    from urllib.parse import quote

    database = sqlite3.connect("file:" + quote(path) + "?mode=ro", uri=True, timeout=30)
    # Broken text is shown as such, and is no reason to stop.
    database.text_factory = lambda text: text.decode("utf-8", "replace")
    database.isolation_level = None
    # All of it as it was at one moment.
    database.execute("BEGIN")
    tables = {name for (name,) in database.execute("SELECT name FROM sqlite_master WHERE type = 'table'")}
    known = set()
    head("rows", "opencode")
    # OpenCode 2 has tables of its own, and copies an older chat as it is opened.
    for table, said in (("session_v2", opencode_2), ("session", opencode_1)):
        if table not in tables:
            continue
        chats = database.execute(
            "SELECT id, directory, title, time_updated, parent_id IS NULL AND time_archived IS NULL FROM " + table
        ).fetchall()
        for chat, cwd, title, at, shown in chats:
            if chat in known:
                continue
            known.add(chat)
            if not shown or at < SINCE * 1000:
                continue
            row({"chat": chat, "cwd": cwd, "title": title, "at": at})
            for user, text in said(database, chat):
                alive()
                if isinstance(text, str) and text:
                    row({"in": chat, "user": user, "text": clean(text)})


def parsed(data):
    try:
        data = json.loads(data)
    except ValueError:
        return {}
    return data if isinstance(data, dict) else {}


def opencode_2(database, chat):
    messages = database.execute(
        "SELECT id, type, data FROM session_message WHERE session_id = ? AND type IN ('user', 'assistant') ORDER BY seq",
        (chat,),
    )
    for message, kind, data in messages:
        data = parsed(data)
        if kind == "user":
            yield True, data.get("text")
            continue
        parts = data.get("content")
        parts = list(parts) if isinstance(parts, list) else []
        # While it is written, an answer's parts are kept beside it.
        beside = database.execute(
            "SELECT data FROM session_part WHERE message_id = ? AND type = 'text' ORDER BY ordinal", (message,)
        )
        parts.extend(parsed(part) for (part,) in beside)
        for part in parts:
            if isinstance(part, dict) and part.get("type") == "text":
                yield False, part.get("text")


def opencode_1(database, chat):
    messages = database.execute(
        "SELECT id, data FROM message WHERE session_id = ? ORDER BY time_created, id", (chat,)
    )
    for message, data in messages:
        role = parsed(data).get("role")
        if role not in ("user", "assistant"):
            continue
        parts = database.execute("SELECT data FROM part WHERE message_id = ? ORDER BY id", (message,))
        for (part,) in parts:
            part = parsed(part)
            if part.get("type") == "text" and part.get("synthetic") is not True:
                yield role == "user", part.get("text")


def tell():
    home = os.path.expanduser("~")

    def folder(name, default):
        return os.environ.get(name) or os.path.join(home, default)

    def logs(name):
        return name.endswith(".jsonl")

    head("home", home)
    lines("claude", os.path.join(folder("CLAUDE_CONFIG_DIR", ".claude"), "projects"), 1, logs,
          (b'"text"', b'"content":"', b'"content": "', b'"aiTitle"'), claude)
    lines("codex", os.path.join(folder("CODEX_HOME", ".codex"), "sessions"), 3,
          lambda name: logs(name) and name.startswith("rollout-"), (b'"message"', b'"session_meta"'), codex)
    lines("copilot", os.path.join(folder("COPILOT_HOME", ".copilot"), "session-state"), 1,
          lambda name: name == "events.jsonl", (b'"session.start"', b'"user.message"', b'"assistant.message"'), copilot)
    lines("pi", os.path.join(folder("PI_CODING_AGENT_DIR", ".pi/agent"), "sessions"), 1, logs,
          (b'"session"', b'"message"', b'"session_info"'), pi)
    gemini_files(os.path.join(home, ".gemini", "tmp"))
    opencode(os.path.join(folder("XDG_DATA_HOME", ".local/share"), "opencode", "opencode.db"))
    head("end")
    out.close()
    sys.stdout.buffer.flush()


try:
    tell()
except Exception as error:
    # The last copy stays: half an answer is not kept. Left at once, as Python
    # 3.12 and later end with a complaint about `out`, which would be the last
    # line and so taken for the reason.
    print("its chats could not be read: " + str(error), file=sys.stderr, flush=True)
    os._exit(1)
