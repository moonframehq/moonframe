# Self-hosted runners

A free organization runs at most five hosted macOS jobs at once, and every
CI run asks for two or three (`checks`, `rune` and, when an app may be
affected, `smoke` on `macos-15`). With many pull
requests open at once, runs waited for a macOS runner long after Linux and
Windows had finished, and the ARM Linux leg built cold every time, its cache
left out to keep the others under GitHub's 10 GB. The twenty hosted jobs
an organization gets at once then filled with x86_64 Linux legs, and runs
queued for hours. Our own machines take those legs instead, for members'
code.

## What runs where

`CI_MACOS_RUNNER`, `CI_LINUX_ARM_RUNNER`, `CI_LINUX_RUNNER` and
`CI_XCODE_RUNNER` are repository variables
(Settings > Secrets and variables > Actions > Variables), each a JSON list
of runner labels:

```json
["self-hosted", "macOS", "ARM64", "tart"]
["self-hosted", "Linux", "ARM64", "tart-linux"]
["self-hosted", "Linux", "X64", "mf-linux"]
["self-hosted", "macOS", "ARM64", "tart"]
```

The `changes` job picks the runners once per run, and `checks`,
`checks-slow` (ARM Linux and Windows), `rune`, `desktop`, `smoke` (Load affected products), the `features` shards, and
the apps' test legs in `products.yml` read them: the `macos-15` legs go to
runners with every label in `CI_MACOS_RUNNER`, the `ubuntu-24.04-arm` legs
to `CI_LINUX_ARM_RUNNER`, and the `ubuntu-24.04` legs to `CI_LINUX_RUNNER`.
`swift` goes to `CI_XCODE_RUNNER`, as it needs Xcode 27 and its iOS simulator
SDK. Every one of our Macs has them, so it names the same labels as
`CI_MACOS_RUNNER`; a Mac that joins without them needs the variable pointed at
a label only the others carry. That label must not be `xcode-27`, which is
GitHub's own runner's and what a fork's job asks for.
Everything else stays hosted: `lint` and the small jobs, `mail` (it builds
a Docker image), Windows, the apps' build and package legs, `package.yml`
and `release.yml`, which make what a release ships, and two of
Moonmail's jobs: S/MIME on macOS, which changes the account's keychains and so
needs a disposable Mac, and the x86 Linux test, which times disk writes that
other VMs' builds slow.

| Run | macOS and Linux legs |
|---|---|
| `main`, a manual run | Our machines |
| Pull request from a branch here, by the owner, a member, or a collaborator | Our machines |
| Pull request from a fork | Hosted |
| Pull request a bot opened (Dependabot) | Hosted Linux, and no macOS |
| Anyone else's pull request (`CONTRIBUTOR`, `NONE`, ...) | Hosted |
| Any other event, should one be added | Hosted |

A bot's pull request skips its macOS jobs, and loads the affected products on
Linux instead: they could only run on GitHub's Macs, of which an organization
gets five at once, and releases need those. `main`'s run checks macOS after the
merge. To check one before, add the `package-macos` label and re-run all jobs.

Unset or empty, a variable leaves its legs hosted, so deleting it is the way
back. A variable that is not one label or a nonempty JSON list of labels
fails the `changes` job rather than queueing jobs for a runner that never
comes.
`scripts/test_ci_runners.py` (`just test-ci-runners`) pins this table
against the workflow's own expressions.

## Trust

A runner that outlives its job is shared by every run it takes, and a run's
build scripts and tests execute as the runner's user: they can leave a
doctored `target/`, a binary in `~/.cargo/bin`, or a LaunchAgent for the
next run. So only members' code runs there, the trust `main` has. The
author must be one GitHub lists as `OWNER`, `MEMBER`, or `COLLABORATOR` on
the pull request; a member whose organization membership is private may be
listed otherwise, and then runs hosted. Bots' branches live here too but
bring in new dependencies' build scripts, so they stay hosted as well.

The table above only binds this repository's copy of `ci.yml`. A fork's
pull request runs the fork's own copy, which can name our runners' labels,
and a runner group that allows public repositories would take it. So the
runners hold the line themselves, and both of these come before either
variable is set:

- **The job-start hook.** Each runner keeps a copy of
  `scripts/ci-runner-job-started.sh` outside its work directory and names
  it in `ACTIONS_RUNNER_HOOK_JOB_STARTED` in its `.env`. Before any step it
  fails every job but a push, a manual run, or a members' pull request,
  judged from the event itself, and it resets the checkout's `.git`
  (hooks removed, settings down to the origin's URL), so nothing an
  earlier job planted there runs during checkout.
  `scripts/ci-clean-self-hosted.sh` fails unless the runner's hook is this
  checkout's copy of the script, so a runner that joins without it, or
  keeps an old one, fails the first members' job it takes instead of
  quietly taking forks' work. Installing it belongs in the runners'
  provisioning (herdr-gpui's `scripts/ci-runners/runners.sh`), and a change
  to the hook means copying it to every runner.
  On a Mac shared with Sheprd's runner, herdr-gpui's
  `scripts/ci-runners/macos/install-job-slot.sh` adds a wait for the Mac's
  one build slot after the hook's own checks. The cleanup accepts those exact
  lines too; run the installer again after copying a new hook there.
- **Approval for every outside contributor.** Settings > Actions > General
  > "Require approval for all external contributors", so no fork's run
  starts unseen.

## Runner groups and a public repository

Runners registered on the organization join a runner group, and a group
serves a public repository only once Settings > Actions > Runner groups >
(the group) > Allow public repositories is on. Without it the jobs wait for
a runner forever. Runners registered on another organization (Sheprd's)
never serve this one: each organization needs runners of its own.

## Preparing a runner

The Mac minis' Tart VMs are managed from herdr-gpui
(`scripts/ci-runners/runners.sh`, its `docs/self-hosted-runners.md`), whose
`setup` already installs what these jobs need:

- macOS: Homebrew, Rust through `rustup` (`rust-toolchain.toml` picks the
  toolchain), Python 3.11 or later, and `jq`. Xcode 27 with its iOS platform
  comes with the VM's image, or is copied from a Mac that has it: `swift`
  needs it.
- Ubuntu 24.04: passwordless `sudo` for `scripts/install-linux-deps.sh`,
  Rust through `rustup` on the runner's `PATH` (`~/actions-runner/.path`),
  Python 3, and swap: one compiler process of the app takes several GB.
- The x86_64 Linux runners are Ubuntu 24.04 libvirt VMs, 8 vCPU, 16 GB
  and 8 GB of swap each: four on a Framework Desktop and three on a Ryzen
  9950X3D. Each carries its host's label (`framework`, `9950x3d`) and the
  shared `mf-linux` that `CI_LINUX_RUNNER` names, and builds through
  `sccache` on the shared cache. Each VM also runs a Sheprd runner, and
  runs one job at a time: while one runner has a job, a service in the VM
  stops the other. Each host suspends idle VMs and resumes them when a job
  asks for their labels.
- Keep the cache's `AWS_*` keys out of the runner's `.env`: jobs inherit
  it, and a tool that finds AWS credentials may act on them (pi then picks
  an Amazon Bedrock model, failing Pilot's test). `RUSTC_WRAPPER` names
  `~/.local/lib/sccache-wrap/sccache`, a copy of
  `scripts/ci-sccache-wrap.sh`, on macOS and Linux: it loads the keys and
  runs the real `sccache`, or the compiler itself while the cache does not
  answer. The file must be named `sccache`: the `cc` crate, which build
  scripts compile C and C++ with, uses `RUSTC_WRAPPER` only under that name,
  so as `sccache-wrap` it cached Rust alone.
- The keys and the cache's address are in `~/.config/sccache-aws.env` (mode
  600): `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY` and `SCCACHE_ENDPOINT`.
  Name the cache by its host name, not its IP, which changes with the
  network. Each compile reads the file, so an edit needs no runner restart;
  one to `.env` does.
- Should a runner's wrapper itself fail, or name `sccache` directly, whose
  server says `Timed out waiting for server startup` while the cache is
  unreachable, the cleanup step of each job catches it: it compiles an empty
  crate first, and if only the wrapper is in the way, it empties
  `RUSTC_WRAPPER` for the job, which then builds without the cache, and warns
  on the run's page. `SCCACHE_LOG=debug SCCACHE_NO_DAEMON=1` on a runner
  names the reason.
- `sccache-wrap` falling back while the cache does not answer leaves the job
  passing, only slower, so that step warns on the run's page then too. Check
  the address from the runner itself: `curl` to `SCCACHE_ENDPOINT` prints
  Garage's `AccessDenied` when all is well. A host whose DNS lacks the LAN's
  names, as Tailscale's does, needs them in its Tart VMs:
  `/etc/resolver/localdomain` with the line `nameserver ROUTER-IP`.
- Zig comes from `mlugg/setup-zig` in the job itself.
- The job-start hook above, with `jq` and Git, on both, and the
  job-completed hook (The build directory, below).

One runner takes one job at a time.

## The build directory

A self-hosted job checks out without `git clean`, into the `.git` the
job-start hook reset, and runs `scripts/ci-clean-self-hosted.sh`, which
removes everything Git does not track except `target/`, so the next build compiles only what changed. The
hosted Rust cache is skipped there.

`target/` keeps every feature set, profile, and dependency version any
branch built, so the script prunes it before a job once it passes three
quarters of `MOONFRAME_CI_TARGET_LIMIT_GB`, or the disk has less than
`MOONFRAME_CI_MIN_FREE_GB` free: incremental caches first, then what no
build has read in `MOONFRAME_CI_STALE_DAYS`, and the whole directory only
if that is not enough.

| Setting | Default |
|---|---|
| `MOONFRAME_CI_TARGET_LIMIT_GB` | 60 |
| `MOONFRAME_CI_MIN_FREE_GB` | 25 |
| `MOONFRAME_CI_STALE_DAYS` | 3 |
| `MOONFRAME_CI_AFTER_FREE_GB` | 25 |

Set them in the runner's `.env` and restart it. A VM that also builds
Sheprd keeps that `target/` too, so the two limits share one disk.

That pruning runs only when a moonframe job starts, so a long moonframe
build could still leave the other organization's next job short of disk.
Each runner therefore also keeps a copy of
`scripts/ci-runner-job-completed.sh`, named in
`ACTIONS_RUNNER_HOOK_JOB_COMPLETED`: after every job, when the disk has
less than `MOONFRAME_CI_AFTER_FREE_GB` free, it drops this checkout's
incremental caches, then its whole `target/` if that is not enough. It
never touches another runner's directory and never fails the job.
The threshold is generous because a runner with sccache (the shared S3
cache above) rebuilds a dropped
`target/` mostly from that cache: a clean `moonframe-app` build took 98 s
warm against 378 s without it.
CI sets `CARGO_INCREMENTAL=0` too (rust-cache does on hosted runners), so
incremental caches only come from local-style builds.
