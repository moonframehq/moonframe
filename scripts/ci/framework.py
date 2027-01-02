"""Run Cargo over the workspace without the apps in apps/.

Cargo joins the features of every crate it builds together, so the apps'
would reach the framework's checks. `just product NAME test` checks an app.
"""
import os
import re
import subprocess
import sys

from plan import PRODUCTS, ROOT


# What one build needs at worst, as it links a test program with every feature.
MEMORY_PER_JOB = 3 * 1024 * 1024


def jobs(meminfo, cpus):
    """How many builds fit this machine's memory, of `/proc/meminfo`.

    Linux kills the linker, and with it the runner, when they do not.
    """
    sizes = re.findall(r"^(?:MemTotal|SwapTotal): +(\d+) kB$", meminfo, re.M)
    return max(1, min(cpus, sum(map(int, sizes)) // MEMORY_PER_JOB))


def limited(env):
    """`env` with Cargo held to what fits, unless it says how many already."""
    if sys.platform != "linux" or "CARGO_BUILD_JOBS" in env:
        return env
    with open("/proc/meminfo") as file:
        meminfo = file.read()
    count = jobs(meminfo, len(os.sched_getaffinity(0)))
    print(f"{count} builds at once, on {os.cpu_count()} processors with:")
    print("\n".join(meminfo.splitlines()[:3]), flush=True)
    return {**env, "CARGO_BUILD_JOBS": str(count)}


def command(subcommand, *args):
    excluded = [arg for app in PRODUCTS for arg in ("--exclude", f"{app}*")]
    return ["cargo", subcommand, "--locked", "--workspace", *excluded, *args]


if __name__ == "__main__":
    # Ubuntu's users have 002, which lets the group change the tests' temporary
    # folders: what keeps private files refuses those, as it should.
    os.umask(os.umask(0o022) | 0o022)
    sys.exit(subprocess.run(command(*sys.argv[1:]), cwd=ROOT, env=limited(dict(os.environ))).returncode)
