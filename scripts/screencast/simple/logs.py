#!/usr/bin/env python3
"""Made-up logs of Claude Code and Codex for the film's map of agents, in the
guest: nobody worked on these. They are in a folder of their own, which
reset.sh has Simple read instead of the real ones. Times are from now back, so
reset.sh writes them again each time.
"""
import datetime, json, os, pathlib, random, shutil, uuid

HOME = pathlib.Path.home()
MADE = HOME / "film" / "logs"
ROOTS = [MADE / "claude" / "projects", MADE / "codex" / "sessions"]
NOW = datetime.datetime.now(datetime.timezone.utc)
PROJECTS = {
    "crumb-site": ["Add an order form", "Photos load too slowly", "Fix the menu on phones", "Opening hours in the footer",
                   "Translate the menu into French", "Try a darker header"],
    "recipes": ["Import my old recipe cards", "Search by ingredient", "Scale amounts for more people", "Print a card"],
    "trail-maps": ["Draw the elevation profile", "Read GPX files", "Offline tiles", "Find the memory leak", "Snap a route to paths",
                   "Faster zooming", "Show huts and water"],
    "synth": ["A low-pass filter", "Tune the envelope", "Record to a file", "Why does it click at the start?"],
    "photo-sorter": ["Group photos by day", "Find duplicates", "Read dates from the files", "Undo a move"],
    "home-server": ["Move backups to the new disk", "Renew the certificate", "Watch the disk space"],
    "thesis": ["Check the references", "Redraw figure 4", "Tidy chapter two"],
}
HELPERS = ["Look for the slow part", "Write the tests", "Review the change", "Read the docs", "Try another way",
           "Check it on a phone", "Compare two libraries"]


def stamp(at):
    return at.isoformat(timespec="milliseconds").replace("+00:00", "Z")


def turns(chance, begin, spent, open_):
    """The prompts and ends of a session that worked `spent` minutes in all."""
    at, count = begin, chance.randint(1, 4)
    for turn in range(count):
        end = at + datetime.timedelta(minutes=spent / count)
        last = open_ and turn == count - 1
        yield at, end, last
        at = end + datetime.timedelta(minutes=chance.uniform(1, 9))


def steps(at, end):
    while at < end:
        yield at
        at += datetime.timedelta(minutes=8)


def write(path, lines, changed):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text("".join(json.dumps(line, separators=(",", ":")) + "\n" for line in lines))
    os.utime(path, (changed.timestamp(), changed.timestamp()))


def claude(path, cwd, title, runs):
    lines, changed = [], NOW
    for at, end, last in runs:
        lines.append({"type": "user", "timestamp": stamp(at), "cwd": cwd, "message": {"role": "user", "content": title}})
        for step in steps(at, end):
            lines.append({"type": "assistant", "timestamp": stamp(step), "message": {"stop_reason": "tool_use", "content": []}})
        lines.append({"type": "assistant", "timestamp": stamp(end),
                      "message": {"stop_reason": "tool_use" if last else "end_turn", "content": []}})
        changed = end
    lines.append({"type": "ai-title", "aiTitle": title})
    write(path, lines, changed)


def codex(path, cwd, title, runs):
    lines, changed = [], NOW
    for at, end, last in runs:
        if not lines:
            lines.append({"timestamp": stamp(at), "type": "session_meta",
                          "payload": {"id": path.stem[-36:], "cwd": cwd, "source": "cli"}})
        lines.append({"timestamp": stamp(at), "type": "event_msg", "payload": {"type": "task_started"}})
        lines.append({"timestamp": stamp(at), "type": "response_item", "payload": {
            "type": "message", "role": "user", "content": [{"type": "input_text", "text": title}]}})
        for step in steps(at, end):
            lines.append({"timestamp": stamp(step), "type": "event_msg", "payload": {"type": "token_count"}})
        lines.append({"timestamp": stamp(end), "type": "event_msg",
                      "payload": {"type": "token_count" if last else "task_complete"}})
        changed = end
    write(path, lines, changed)


def main():
    shutil.rmtree(MADE, ignore_errors=True)
    chance = random.Random(8)
    everything = [(project, title) for project, titles in PROJECTS.items() for title in titles]
    chance.shuffle(everything)
    for index, (project, title) in enumerate(everything):
        cwd = HOME / "code" / project
        (cwd / ".git").mkdir(parents=True, exist_ok=True)
        working = index < 4
        spent = chance.choice([9, 14, 22, 35, 60, 110])
        hours = 0 if working else 1.5 + (index - 4) * 1.55 + chance.uniform(0, 1.5)
        begin = NOW - datetime.timedelta(hours=hours, minutes=spent + 30)
        if working:
            # Ends a minute ago at the latest, whatever the breaks between its turns.
            runs = [(NOW - datetime.timedelta(minutes=spent + 1), NOW - datetime.timedelta(minutes=1), True)]
        else:
            runs = list(turns(chance, begin, spent, False))
        name = str(uuid.UUID(int=chance.getrandbits(128), version=4))
        if index % 3 == 1:
            codex(ROOTS[1] / runs[0][0].strftime("%Y/%m/%d") / f"rollout-{name}.jsonl", str(cwd), title, runs)
            continue
        folder = ROOTS[0] / str(cwd).replace("/", "-")
        claude(folder / f"{name}.jsonl", str(cwd), title, runs)
        for helper in chance.sample(HELPERS, chance.choice([1, 2, 3, 4, 5])):
            at, end, last = runs[-1]
            start = at + (end - at) * chance.uniform(0.1, 0.4)
            stop = start + (end - start) * chance.uniform(0.4, 0.95)
            path = folder / name / "subagents" / f"agent-{chance.getrandbits(40):010x}.jsonl"
            claude(path, str(cwd), helper, [(start, stop, last and chance.random() < 0.6)])
            path.with_suffix(".meta.json").write_text(json.dumps({"description": helper}))


main()
