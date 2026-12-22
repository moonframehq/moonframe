"""Run both native headless hosts and validate their actual observations."""

import argparse
import itertools
import json
import os
from pathlib import Path
import subprocess
import sys


ROOT = Path(__file__).resolve().parents[3]
HOSTS = {
    "GPUI": [
        "-p",
        "moonframe",
        "--no-default-features",
        "--features",
        "markdown,alacritty,docs,messaging,studio",
    ],
    "Rune": ["-p", "moonframe-rune"],
}
LOCALES = {
    "en-US": "Filter visible files",
    "fr": "Filtrer les fichiers",
}
WIDTHS = (239, 320)
STAGES = ("before", "applied", "worked", "undone")
PREFIX = "HOST_PARITY "
DONE = "HOST_PARITY_DONE "
UNKNOWN = {
    "os_screen_reader": "unknown",
    "native_ime_composition": "unknown",
    "physical_presentation_time": "unknown",
}


def sessions():
    return itertools.product(HOSTS, (False, True), LOCALES)


def expected_keys():
    return {
        (*session, width, stage)
        for session in sessions()
        for width in WIDTHS
        for stage in STAGES
    }


def identity(row):
    host, dark, locale = row["host"], row["dark"], row["locale"]
    if host not in HOSTS or type(dark) is not bool or locale not in LOCALES:
        raise ValueError(f"invalid session identity {row!r}")
    return host, dark, locale


def validate_row(row):
    session = identity(row)
    width, stage = row["width"], row["stage"]
    if type(width) is not int or width not in WIDTHS or stage not in STAGES:
        raise ValueError(f"invalid checkpoint identity {row!r}")
    key = (*session, width, stage)
    edited = stage in ("applied", "worked")
    later = stage in ("worked", "undone")
    minimum = 232 if edited else 240
    selected = "docs/notes.txt" if later else "main.rs"
    expected = {
        "minimum": minimum,
        "shown": width >= minimum,
        "drawn_size": width >= minimum,
        "selection": selected,
        "open": ["docs", "tests"] if later else [],
        "filter": LOCALES[session[2]],
        "focused_textbox": LOCALES[session[2]],
        "accessible_button": selected,
    }
    for field, value in expected.items():
        actual = row.get(field)
        if type(actual) is not type(value) or actual != value:
            raise ValueError(f"{key} {field} expected {value!r}, observed {actual!r}")
    return key


class Evidence:
    def __init__(self):
        self.rows = {}
        self.finished = set()
        self.errors = []

    def consume(self, host, output):
        for line in output.splitlines():
            if not line.startswith((PREFIX, DONE)):
                continue
            try:
                complete = line.startswith(DONE)
                payload = line[len(DONE if complete else PREFIX) :]
                record = json.loads(payload)
                session = identity(record)
                if session[0] != host:
                    raise ValueError(f"{host} emitted another host's evidence")
                if session in self.finished:
                    raise ValueError(f"evidence after completion {session}")
                if complete:
                    self.finished.add(session)
                    continue
                key = validate_row(record)
                if key in self.rows:
                    raise ValueError(f"duplicate checkpoint {key}")
                self.rows[key] = record
            except (KeyError, TypeError, ValueError) as error:
                self.errors.append(f"{host} invalid evidence: {error}")

    def report(self):
        errors = list(self.errors)
        missing = expected_keys() - self.rows.keys()
        for key in sorted(missing):
            errors.append(f"missing checkpoint {key}")
        for session in sorted(set(sessions()) - self.finished):
            errors.append(f"missing final keyboard proof {session}")
        for dark, locale, width, stage in itertools.product(
            (False, True), LOCALES, WIDTHS, STAGES
        ):
            pair = [self.rows.get((host, dark, locale, width, stage)) for host in HOSTS]
            if any(row is None for row in pair):
                continue
            left, right = [
                {k: v for k, v in row.items() if k != "host"} for row in pair
            ]
            if left != right:
                errors.append(
                    f"host divergence {(dark, locale, width, stage)}: {left} != {right}"
                )
        return {
            "headless": "fail" if errors else "pass",
            "observations": [self.rows[key] for key in sorted(self.rows)],
            "completed_sessions": [list(key) for key in sorted(self.finished)],
            "errors": errors,
            "outside_headless_scope": UNKNOWN,
        }


def run_host(host, flags, evidence):
    env = os.environ.copy()
    env.update(
        CARGO_BUILD_JOBS="2",
        CARGO_PROFILE_DEV_DEBUG="0",
        CARGO_PROFILE_TEST_DEBUG="0",
    )
    for key in (
        "MOONFRAME_LANG",
        "MOONFRAME_RUNE_GALLERY",
        "MOONFRAME_RUNE_PREVIEW_ONLY",
    ):
        env.pop(key, None)
    command = [
        "cargo",
        "test",
        "--locked",
        *flags,
        "--lib",
        "relay::host_parity::",
        "--",
        "--nocapture",
        "--test-threads=1",
    ]
    print(f"Running {host}: {' '.join(command)}", file=sys.stderr, flush=True)
    try:
        result = subprocess.run(
            command,
            cwd=ROOT,
            env=env,
            capture_output=True,
            text=True,
            timeout=1800,
            check=False,
        )
    except (OSError, subprocess.TimeoutExpired) as error:
        evidence.errors.append(f"{host} could not complete: {error}")
        return
    evidence.consume(host, result.stderr)
    if result.returncode:
        evidence.errors.append(f"{host} cargo exited {result.returncode}")
        print(result.stdout, file=sys.stderr)
        print(result.stderr, file=sys.stderr)
    else:
        print(result.stdout, file=sys.stderr)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--json",
        type=Path,
        help="Write the evidence report, including failures and unknowns.",
    )
    args = parser.parse_args()
    evidence = Evidence()
    for host, flags in HOSTS.items():
        run_host(host, flags, evidence)
    report = evidence.report()
    if args.json:
        args.json.write_text(
            json.dumps(report, indent=2, ensure_ascii=False) + "\n",
            encoding="utf-8",
        )
    for error in report["errors"]:
        print(error, file=sys.stderr)
    print(
        f"Headless {report['headless']}: "
        f"{len(report['observations'])}/{len(expected_keys())} observations, "
        f"{len(report['completed_sessions'])}/{len(set(sessions()))} sessions"
    )
    for boundary, status in UNKNOWN.items():
        print(f"{boundary}: {status}")
    return 1 if report["errors"] else 0


if __name__ == "__main__":
    sys.exit(main())
