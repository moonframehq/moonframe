#!/usr/bin/env python3
"""Puts a day out of the agents' own logs into real-day.luau.

    real-day.py DAY.json OUT.luau [HOURS-IN]

DAY.json is a transcript of moonkit-agent-talk with a `from`, as
moonframe-runs answers to `{ look = true, talk = true }`. OUT.luau then holds
what the user and their agents wrote: keep it out of the repository.
"""
import json
import math
import re
import sys
from datetime import datetime
from pathlib import Path


def lua(value):
    if isinstance(value, bool):
        return "true" if value else "false"
    if isinstance(value, (int, float)):
        return f"{value:.2f}".rstrip("0").rstrip(".")
    if isinstance(value, str):
        text = value.replace("\\", "\\\\").replace('"', '\\"').replace("\n", " ")
        return f'"{text}"'
    if isinstance(value, list):
        return "{" + ",".join(lua(one) for one in value) + "}"
    return "{" + ",".join(f"{key}={lua(one)}" for key, one in value.items() if one is not None) + "}"


def plain(text):
    """The words without the marks that lay them out."""
    text = re.sub(r"::?[a-z]+\[|\*\*|`|^#+ ", "", text, flags=re.M)
    return " ".join(text.replace("]", "").split())


def key(party):
    if isinstance(party, str):
        return "you"
    if "agent" in party:
        return party["agent"]
    shared = party.get("shared")
    if isinstance(shared, dict):
        return "board " + shared["board"]
    return shared or str(party.get("unknown"))


GROUPS = {
    "talk": {"prompt", "reply", "task", "answer", "question", "message"},
    "control": {"permission", "plan", "stop", "failure"},
    "chats": {"start", "report", "typed", "continued"},
    "shared": {"shared"},
    "own": {"woken"},
}


def main():
    day = json.loads(Path(sys.argv[1]).read_text())
    agents = {agent["id"]: agent for agent in day["agents"]}
    said = []
    for message in day["messages"]:
        kind = message["kind"]
        name = kind if isinstance(kind, str) else next(iter(kind))
        words = message["words"]
        text = words["said"]["text"] if isinstance(words, dict) else ""
        if words == "sealed":
            text = "Codex keeps these words private"
        said.append({
            "t": (message["at"] - day["from"]) / 60000,
            "from": key(message["from"]),
            "to": key(message["to"]),
            "kind": name,
            "group": next(group for group, kinds in GROUPS.items() if name in kinds),
            "text": plain(text)[:110],
        })

    def root(who):
        seen = set()
        while who in agents and agents[who].get("parent") and who not in seen:
            seen.add(who)
            who = agents[who]["parent"]
        return who

    chats, count, first = [], {}, {}
    for one in said:
        for who in {root(one["from"]), root(one["to"])}:
            if who in agents and who not in count:
                chats.append(who)
            count[who] = count.get(who, 0) + 1
        if one["kind"] == "prompt" and one["to"] not in first:
            first[one["to"]] = one["text"]

    def project(who):
        parts = [part for part in (agents[who].get("folder") or "").split("/") if part]
        if "worktrees" in parts[:-1]:
            return parts[parts.index("worktrees") + 1]
        return parts[-1] if parts else "home"

    def title(who):
        name = agents[who].get("name") or first.get(who) or "Chat"
        words, out = name.split(), ""
        for word in words:
            if len(out) + len(word) > 24:
                return (out or word[:24]) + "…"
            out = f"{out} {word}".strip()
        return out

    # A project's chats side by side, all around the user in two rings.
    projects = sorted({project(who) for who in chats}, key=lambda one: -sum(project(who) == one for who in chats))
    chats.sort(key=lambda who: (projects.index(project(who)), -count[who]))
    people = [{"id": "you", "name": "You", "role": "you", "x": 335, "y": 240, "count": count.get("you", 0)}]
    for at, who in enumerate(chats):
        angle = -math.pi / 2 + 2 * math.pi * at / len(chats)
        wide, high = (284, 200) if at % 2 == 0 else (182, 112)
        people.append({
            "id": who, "name": title(who), "role": "chat", "project": projects.index(project(who)) + 1,
            "app": agents[who]["app"], "count": count[who],
            "x": 335 + wide * math.cos(angle), "y": 236 + high * math.sin(angle),
        })
    things = [who for who in count if who not in agents and who != "you"]
    for at, who in enumerate(sorted(things, key=lambda who: -count[who])):
        people.append({"id": who, "name": who.capitalize(), "role": "thing", "x": 400 - 130 * at, "y": 298, "count": count[who]})
    known = {person["id"] for person in people}
    for one in said:
        for end in ("from", "to"):
            if one[end] not in known:
                one["helper"] = True
                one[end] = root(one[end])

    at = float(sys.argv[3]) * 60 if len(sys.argv) > 3 else said[-1]["t"] if said else (day["at"] - day["from"]) / 60000
    start = datetime.fromtimestamp(day["from"] / 1000)
    made = {"at": at, "from": start.hour * 60 + start.minute, "projects": projects, "people": people, "said": said}
    source = Path(__file__).with_name("real-day.luau").read_text()
    lines = source.splitlines()
    place = next(at for at, line in enumerate(lines) if line.startswith("local DAY: Day = "))
    lines[place] = f"local DAY: Day = {lua(made)}"
    Path(sys.argv[2]).write_text("\n".join(lines) + "\n")
    print(f"{len(said)} messages, {len(chats)} chats, {len(projects)} projects")


if __name__ == "__main__":
    main()
