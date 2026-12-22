"""Validate the recorded joins from the extracted kit without running app code."""
import json

from observations import HOSTS, WIDTHS, extract, need
from replay import PIN, RAW, RECORD, digest, join, normalize


def main():
    raw = RECORD.read_bytes()
    need(digest(raw) == PIN.read_text().strip(), "receipt digest")
    cases = json.loads(raw)["cases"]
    original = {h: extract(RAW / "transfer-workflow" / f"{h.lower()}.log", h) for h in HOSTS}
    repeats = [
        {h: extract(RAW / "transfer-integrated" / f"{h}{suffix}.log", h) for h in HOSTS}
        for suffix in ("", "-repeat")
    ]
    for width, case in zip(WIDTHS, cases, strict=True):
        draw = case["core"]
        normalize(draw)
        for study in (original, *repeats):
            observations = [study[h][width, trace] for h in HOSTS for trace in ("false", "true")]
            if study is original:
                need(observations == case["observed"], "receipt differs from original renderer logs")
            join(draw, observations)


if __name__ == "__main__":
    main()
