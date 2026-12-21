"""Time an installed ARM64 scene worker, excluding GTK layout and scanout."""

from statistics import median, quantiles
from time import perf_counter_ns

from check_apps import Apps, require_disposable_home


def measure(name):
    client = Apps()
    samples = []
    try:
        client.start(name)
        for index in range(1050):
            start = perf_counter_ns()
            if name == "convert":
                client.send(value=str(index))
            else:
                client.send("Add")
            if index >= 50:
                samples.append((perf_counter_ns() - start) / 1000)
    finally:
        client.doCleanups()
    print(f"{name} ({len(samples)} actions), median {median(samples):.1f} µs, "
          f"p95 {quantiles(samples, n=100)[94]:.1f} µs")


if __name__ == "__main__":
    measure("convert")
    require_disposable_home()
    measure("tally")
