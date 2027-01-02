#!/usr/bin/env python3
"""Photographs the opening grid's windows that no scene of the film shows:

  windows.py SKILL_DIR MACHINE

Each is Simple's own window in the virtual Mac, with a chat the scripted agent
answers (peer.py) or one of Simple's examples. They are written to
target/film/windows/, for screens.py.
"""
import subprocess
import sys
import time
from pathlib import Path

skill, machine = sys.argv[1:3]
sys.path.insert(0, skill + "/scripts")
import screencast  # noqa: E402

HERE = Path(__file__).parent
OUT = Path("target/film/windows")
# Clicks are in the screenshot's pixels, as in features/simple-tour.json. The
# first list of examples is in a smaller window, and the button that shows the
# panel, once a chat has a window, moves the others.
FIRST = [(2166, 732), (870, 1375), (2215, 1100)]  # past chats, Examples, the offers
PAST_CHATS, EXAMPLES = (2665, 150), (560, 1575)
EXAMPLE = {"offers": None, "run": (1017, 1149), "move": (1451, 1149), "toast": (2322, 1149)}
NEW_CHAT, NEW_CHAT_AGAIN = (2733, 150), (2665, 150)
ASKED = {
    "drums": "Make me a drum pattern for a late bus ride.",
    "recipe": "I'm making blueberry pancakes for four.",
    "invoice": "Write the invoice for the library's garden.",
    "colors": "Pick colors for my pottery shop.",
}


def act(*action):
    screencast.act(machine, list(action))


def click(*places):
    for x, y in places:
        act("click", x, y)
        time.sleep(1.3)


def shoot(name):
    act("hover", 1595, 60)  # off the window, so nothing in it is lit
    time.sleep(0.8)
    screencast.machine(machine, "screenshot", str(OUT / f"{name}.png"))


screencast.CONFIG = screencast.load_config(HERE / "screencast.config.json")
screencast.VARIANT = "default"
OUT.mkdir(parents=True, exist_ok=True)
act("exec", 'sh "$HOME/film/reset.sh"')
for name, card in EXAMPLE.items():
    click(*([PAST_CHATS, EXAMPLES, card] if card else FIRST))
    time.sleep(1.2)
    shoot(name)
new = NEW_CHAT
for name, prompt in ASKED.items():
    click(new)
    new = NEW_CHAT_AGAIN
    act("type", prompt)
    act("key", "return")
    time.sleep(6)
    shoot(name)
