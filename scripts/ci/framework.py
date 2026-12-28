"""Run Cargo over the workspace without the apps in apps/.

Cargo joins the features of every crate it builds together, so the apps'
would reach the framework's checks. `just product NAME test` checks an app.
"""
import os
import subprocess
import sys

from plan import PRODUCTS, ROOT


def command(subcommand, *args):
    excluded = [arg for app in PRODUCTS for arg in ("--exclude", f"{app}*")]
    return ["cargo", subcommand, "--locked", "--workspace", *excluded, *args]


if __name__ == "__main__":
    # Ubuntu's users have 002, which lets the group change the tests' temporary
    # folders: what keeps private files refuses those, as it should.
    os.umask(os.umask(0o022) | 0o022)
    sys.exit(subprocess.run(command(*sys.argv[1:]), cwd=ROOT).returncode)
