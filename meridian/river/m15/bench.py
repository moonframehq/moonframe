"""Compare launcher snapshot handling on this checkout and a saved M14 shell."""

from importlib.util import module_from_spec, spec_from_file_location
from pathlib import Path
from statistics import median
import sys
import timeit

RIVER = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(RIVER / "m14"))


class Channel:
    def __init__(self, packet):
        self.packet = packet

    def recv(self, limit):
        return self.packet[:limit]


def measure(name, path, packet):
    spec = spec_from_file_location(name, path)
    module = module_from_spec(spec)
    spec.loader.exec_module(module)
    channel = Channel(packet)

    def update():
        state = module.State.receive(channel)
        for app in module.APPS:
            state.indicator(app)
            state.allows(app)

    return timeit.Timer(update)


if __name__ == "__main__":
    running = b'{"running":["tasks","tally"],"notice":""'
    timers = {
        "M14": measure("before", sys.argv[1], running + b'}'),
        "M15": measure("after", RIVER / "m10/shell/shell.py",
                       running + b',"other":[],"desk":1,"focused":"tasks"}'),
    }
    results = {name: [] for name in timers}
    for n in range(11):
        for name in list(timers)[::1 if n % 2 == 0 else -1]:
            results[name].append(timers[name].timeit(10000) * 100)
    for name, times in results.items():
        print(f"{name} median {median(times):.3f} us per snapshot and six rows")
