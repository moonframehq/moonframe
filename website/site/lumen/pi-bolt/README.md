# Lumen, Pi-Bolt and Pi over 100 turns

This follow-up compares the same three binaries on two boots of one Ubuntu
24.04.5 x86-64 VM with 10 vCPUs and 12 GiB RAM on a shared Ryzen 9 9950X3D.
Each boot has 12 rounds per storage setting. The second boot was a replay
after the storage diagnostics. We kept every attempt from both batches.
Treat small differences as descriptive. The two boots disagree on which
agent had the lowest median total on disk.

## Verify the published results

Save [runs.csv](runs.csv), [observations.zip](observations.zip) and
[replay.py](replay.py) together. Use Python 3.11 or later.

```sh
python3 -B replay.py
```

This reads the ZIP in memory. It checks the included checksums, the order
and completeness of each batch, the request and time sums for 100 turns,
the functional checks and the CSV against the original JSON lines. It prints
the storage controls, traced payload sizes and pooled medians. No agents
or network are needed. The ZIP contains the following observations.

- Each batch has 72 chats in `benchmark.jsonl` and 12 separate checks in
  `evals.jsonl` for streaming, cancellation, reading a file and resuming.
- `control.jsonl` contains 18 additional chats from the storage experiment.
- `writes.csv` lists the lengths of successful session-file writes from
  three more chats under strace, indexed separately for history and journal.

Only the 144 benchmark chats enter the comparison. Each starts a new process,
home and workspace. A loopback server sends identical Responses events,
withholding each reply's tail until the first text reaches the harness.
There is no live model or GUI. Each agent constructs its own requests.
Total time is startup plus the 100 prompt-to-idle intervals, excluding
sampling pauses and teardown. Each column has its own median. Warm time
is each chat's median turn duration after turn one. Idle memory is process
tree PSS after a 150 ms pause. The CSV records bytes and milliseconds.

## Repeat one batch

Use a disposable Linux VM with Bubblewrap, unprivileged user namespaces,
system Python 3.11+ and ext4 storage. Use the
[Sheprd evaluator](https://github.com/sheprd-labs/sheprd/tree/990e66c62163b7e032d314d23a71dd8109c26bd0/scripts/harness_eval)
at `990e66c62163b7e032d314d23a71dd8109c26bd0`. Its Rust sources match
the release helper built at `a8bed7188e08e8df20232374c8edc20204060f48`
with Rust 1.100.1. From the evaluator repository root, build the helper
and stage the standalone Linux x86-64 binaries in a private folder.

```sh
umask 077
mkdir -p trial-bin trial-home
cargo build --locked --release -p sheprd-acp --bin sheprd-acp --features lumen
cp target/release/sheprd-acp trial-bin/
```

Copy stock Pi 1.12.0 as `trial-bin/pi`. From the
[Pi-Bolt 1.7.4 release](https://github.com/opensec-git/Pi-Bolt/releases/tag/pi-bolt-v1.7.4),
use the default JIT-off `pi-bolt-linux-x64.tar.xz` archive. Its executable
is named `pi`. Copy it as `trial-bin/pi-bolt`. Check the two agent binaries
against the full SHA-256 values in the CSV. A local helper build can have
a different hash. Keep both Pi programs out of system paths. The driver
mounts only one at a time, under its own name, for Sheprd's Pi RPC bridge.

Put the downloaded script at `$PWD/replay.py`. Keep `trial-home` on disk.
Use a loopback-only network namespace for the driver, for example with
systemd on an isolated guest. Each attempt also gets its own Bubblewrap
namespace. Use a new output directory each time.

```sh
sudo systemd-run --quiet --pipe --wait --collect -p PrivateNetwork=yes -p UMask=0077 \
  --uid="$(id -un)" --working-directory="$PWD" /usr/bin/env -i \
  HOME="$PWD/trial-home" TMPDIR="$PWD/trial-home" LANG=C.UTF-8 \
  PATH=/usr/bin:/bin PYTHONPATH="$PWD/scripts" \
  python3 -B replay.py --run trial-bin batch-1
```

Repeat after a guest reboot with `batch-2`. Each invocation runs the four
checks per agent first, then shuffles all six agent orders twice with seed
377. The two settings use the same order within a round and alternate which
setting runs first. The original driver and the replay use the same pinned
`isolation.attempt` implementation. The replay produces one CSV per batch.
The published CSV adds a batch number to each row.

## Where the disk writes came from

Every measured disk chat produced the same Linux process tree
`/proc/PID/io` write count for its agent. In three additional pairs per
agent, we held the workload and ext4 workspace fixed and mounted only
the agent's session directory on tmpfs for the second chat of each pair.

| Agent | All on disk, bytes | Session in RAM, bytes | Difference, bytes |
| --- | ---: | ---: | ---: |
| Lumen | 8,814,592 | 2,002,944 | 6,811,648 |
| Pi-Bolt | 2,195,456 | 2,011,136 | 184,320 |
| Pi | 2,195,456 | 2,015,232 | 180,224 |

To reproduce the control, use the same `long` task and
`isolation.sandbox` with a fresh disk scratch directory. Before both runs,
create the session path beneath the scratch directory and allow the
runner's `HOME.mkdir` to accept that precreated home. In the second run
insert `--perms 0700 --tmpfs PATH` before the sandbox's Python command.
PATH was `/tmp/home/s/sheprd/app/moltis` for Lumen and
`/tmp/home/.pi/agent/sessions` for Pi and Pi-Bolt. Keep the common Sheprd
transcript, databases and other state on disk. All three repetitions agreed.

We separately ran each disk workload with `strace -f -yy -s 0` inside
the sandbox, tracing writes, syncs, renames and unlinks. We matched temporary
files to their rename destinations and counted only the session paths above.
The traced runs and controls contribute no timings to the charts.

Lumen wrote 102 JSON snapshots, including two setup writes. The snapshots
after turns 1, 10, 50 and 100 measured 1,962, 11,352, 53,192 and 105,495
bytes. The [checkpoint writer](https://github.com/sheprd-labs/sheprd/blob/a8bed7188e08e8df20232374c8edc20204060f48/crates/sheprd-acp/src/moltis/session/checkpoint.rs#L45-L81)
reuses encoded history in memory but writes the full prefix to each new file.
[Publication](https://github.com/sheprd-labs/sheprd/blob/a8bed7188e08e8df20232374c8edc20204060f48/crates/sheprd-acp/src/moltis/session.rs#L333-L355)
syncs the file, atomically replaces the snapshot and syncs its directory.
The [interruption journal](https://github.com/sheprd-labs/sheprd/blob/a8bed7188e08e8df20232374c8edc20204060f48/crates/sheprd-acp/src/moltis/journal.rs)
also saves the current prompt and streamed text. We observed 404 fsync
and 100 fdatasync calls in that directory. This protects recovery across
interruptions. Rewriting a growing history also makes cumulative writes
grow roughly quadratically for fixed-size turns until compaction.

Snapshot writes totaled 5,372,695 bytes and journal writes 109,576 bytes.
Pi-Bolt appended 180,244 bytes to one JSONL file and Pi wrote 178,187.
These are syscall payload lengths. Linux storage accounting also reflects
filesystem block allocation and repeated writeback. Neither measure directly
reports physical SSD traffic or establishes how much latency each sync added.
