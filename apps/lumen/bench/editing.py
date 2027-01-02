"""Replay seeded editing sequences through tmux and check each submitted prompt."""

import argparse
import random
import shutil

from test_terminal import Terminal, answer


def editing_case(rng, keys):
    # Each inserted string in this corpus is one grapheme, including the
    # decomposed accent. Track the two sides of the cursor independently.
    left, right = list("start "), []
    sequence = []
    for _ in range(60):
        key = rng.choice(keys)
        # Home with an empty draft opens history. Stay in the editor here.
        if key == "Home" and not (left or right):
            key = "C-a"
        sequence.append(key)
        match key:
            case "Left":
                if left:
                    right.append(left.pop())
            case "Right":
                if right:
                    left.append(right.pop())
            case "DC":
                if right:
                    right.pop()
            case "BSpace":
                if left:
                    left.pop()
            case "Home" | "C-a":
                right.extend(reversed(left))
                left.clear()
            case "End" | "C-e":
                left.extend(reversed(right))
                right.clear()
            case "C-w":
                while left and left[-1].isspace():
                    left.pop()
                while left and not left[-1].isspace():
                    left.pop()
            case "C-u":
                left.clear()
                right.clear()
            case _:
                left.append(key)
    return sequence, "".join(left + right[::-1]) + "!"


def exercise(seed):
    rng = random.Random(seed)
    edits = ["Left", "Right", "DC", "BSpace", "Home", "End", "C-a", "C-e", "C-w", "C-u"]
    keys = edits + list("abcdef ") * 3 + ["界", "é", "e\u0301", "🪁"]
    replies = [f"FINISHED{i:03}" for i in range(15)]
    terminal = Terminal()
    for theme in ["Studio", "Paper", "Dusk", "Bare"]:
        with terminal.chat(*map(answer, replies), theme=theme) as requests:
            for i, reply in enumerate(replies):
                width = rng.choice([40, 41, 48, 62, 72, 91, 92, 100, 140])
                height = rng.choice([13, 14, 15, 22, 31])
                terminal.tmux("resize-window", "-x", str(width), "-y", str(height))
                sequence, expected = editing_case(rng, keys)
                terminal.keys("start ")
                for start in range(0, len(sequence), 15):
                    terminal.keys(*sequence[start:start + 15])
                terminal.keys("C-e", "!", "Enter")
                terminal.expect(reply)
                actual = requests[i]["input"][-1]["content"][0]["text"]
                terminal.assertEqual(actual, expected,
                                     f"seed={seed} {theme} {width}×{height} turn={i} {sequence!r}")
        print(f"{theme} passed {len(replies)} prompts with seed {seed}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--seed", type=int, default=4569)
    if not shutil.which("tmux"):
        parser.error("tmux is required")
    exercise(parser.parse_args().seed)
