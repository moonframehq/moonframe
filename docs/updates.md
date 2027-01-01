# Updates

An app on Moonframe can update itself from its GitHub releases. Name the
repository it is released from, and the app menu gets **Check for
Updates…**, under About:

- It asks GitHub for the repository's newest release
  (`/repos/OWNER/REPO/releases/latest`: published, not a draft or
  pre-release, unless Beta Releases is on) and compares the release's tag
  with the running version.
- If the release is newer, a dialog offers it. Installed builds get
  **Install and Relaunch** on every desktop platform:
  - **macOS**: downloads the release's `.dmg` (or `.zip`), verifies it
    against `SHA256SUMS`, checks that its `.app` has the same bundle id and
    Developer ID team as the running app, swaps it in on quit, and relaunches
    with the same arguments (`--user`, `--profile`), rolling back if the new
    app cannot open.
  - **Windows**: downloads the release's `-setup.exe` installer (or portable
    `.zip`), verifies it against `SHA256SUMS`, checks that its Authenticode
    signer matches the running executable when signed, installs silently or
    swaps the folder on quit, and relaunches.
  - **Linux**: downloads the release's `.tar.gz`, verifies it against
    `SHA256SUMS`, surgically swaps the installed binary and its `share/` or
    `app/` assets on quit (leaving sibling apps in shared prefixes untouched),
    and relaunches.
  It waits while a mod holds `app:guard`: the dialog refuses to start, and
  an install already downloading waits for the app to leave.
  One copy of the app installs at a time. Runs from source offer
  **Download**, which opens the build for this platform in the browser, and
  **Release Notes**, which opens the release's page.
- An installed app (a bundle, a Linux install, or an app on the library
  built for release) also checks by itself every hour, at launch if one is
  due and while it stays open, whatever Developer Mode says. It says
  something only when there is a newer release: a small pill at the top of
  the window, which takes no focus, with **What's new**, **Update** (or
  **Download**) and a × for later. A version put off, there or with the
  dialog's Later, is not offered again until a newer one is out; Check for
  Updates still offers it. A check that cannot reach GitHub is tried again
  an hour later. Runs from source check only when asked.
- A shell can draw that offer itself, in place of the pill: see
  [Drawing the offer](#drawing-the-offer).
- GitHub answers 60 requests an hour from one address without signing in,
  for every app there together. So in a repository that releases several
  apps, or with Beta Releases on, an hourly check is one request, for the
  100 newest releases; once a day, and when asked, it reads them all.
- **Beta Releases**, under Check for Updates, lets the user take
  pre-releases too: with it checked, the check reads the repository's
  releases (`/repos/OWNER/REPO/releases`) and offers the one with the
  highest version, pre-release or not (never a draft). Turning it on looks
  for one at once. The choice is kept per app and profile; it starts off.
  Turning it off again offers nothing until a published release is newer
  than the beta running.

The starter checks `moonframehq/moonframe`.

<img src="screenshots/check-for-updates.png" alt="The update dialog: Moonframe 20261028.1 is available, You have 0.1.0, with Download, Release Notes and Later buttons" width="380">

## Naming the repository

An app on the library names it, with its version:

```rust
moonframe::Moonframe::new("notes")
    .title("Notes")
    .version(env!("CARGO_PKG_VERSION"))
    .updates("example/notes")
    .run()
```

When that repository releases several apps, each tags its releases with a
prefix and names it: `.update_tags("notes-v")` reads only `notes-v1.2.3` tags,
where the default takes the repository's latest release.

An app package (a profile) names it in `moonframe.toml`, with the version it
compares releases with; `just bundle-app NAME` writes that version into the
bundle too:

```toml
[app]
name = "notes"
title = "Notes"
version = "1.2.0"
updates = "example/notes"
```

A profile with `[release]` in `moonframe.toml` (all apps shipped in
Moonframe's `apps-v<version>` releases) automatically checks
`moonframehq/moonframe`'s `apps-v*` releases and its own, `<name>-v*`, takes
the newest, and matches only its own `<Title>-*` platform asset. A profile with neither `updates` nor `[release]`
has no Check for Updates: Moonframe's own updates are the starter's. A profile
running in the starter's `.app` (not a bundle of its own) never replaces that
`.app`; it opens the release instead.

A shell can also place the check itself, in a menu or on a button, with the
command `check-for-updates`:

```lua
{ title = "Help", items = { { label = "Check for Updates…", command = "check-for-updates" } } }
```

## Drawing the offer

`app.update` says what is offered: `version`, `current` (the one running),
`page`, `installs` (or it opens the download), `notes`, and its `step`:
`"offered"`, `"downloading"` with its `percent`, then `"installing"`. It is nil
with nothing to offer. Simple's title bar draws it (`apps/simple/components/update-button.luau`).

With nothing to offer, its step is `"updated"` when an installed app runs a
newer version than the one whose news the user last saw, however it was
installed: `version` is the one running, `since` the last seen, `repo` the
repository and `tags` what its release tags may start with (`""` where a tag may
be the version alone), so that the shell
can say, or have an agent say, what changed. It stays so over launches and
further updates until `app:update` is sent `"seen"`. The first launch only
notes its version. Simple shows **What's new**: a click starts a chat that asks
what changed, with a note to its agent, not shown, of where the diff is
(`apps/simple/components/whats-new.luau`).

Only the shell, or a component it draws, answers it, with `app:update`:

- `"draw"`, from `init`: it draws the offer and the download from here on. The
  app's pill and progress note stay away until what asked is unmounted.
- `"install"`: downloads it, then starts the app again.
- `"cancel"`: stops the download and offers it again. Too late once it is all in.
- `"seen"`: the user saw what is new, or put it away: `"updated"` ends, in every window.
- `"later"`: puts this version off until a newer one is out.

What asked to draw is sent `"ended"` once nothing is offered any more, as when
an install fails: close what it opened, or it opens again on the next offer.

`notes` are the bullets of the releases since the running version, newest
first, without the "by @someone in <link>" and the new contributors GitHub
adds: at most 40 lines, as plain text. A release with no bullets has none. An app released from
Moonframe's repository gets those of the pull requests named for it, as in
"Simple: a map of your disk" (`scripts/release/app-notes.py`).

## Releasing your app

Moonframe writes the release files for you: each build as an archive named
for its version and platform, and `SHA256SUMS`, which the update is checked
against. Attach everything in the folder to a GitHub release tagged with the
version (`v1.2.3`).

**An app on the library** (its own crate, `moonframe init`):

```sh
cargo run --release -- bundle --dist dist
# dist/Notes-1.2.3-aarch64-apple-darwin.zip, dist/SHA256SUMS
gh release create v1.2.3 dist/*
```

**An app package** (a profile, `moonframe app new`), from a Moonframe
checkout:

```sh
just release-app notes            # or: DIST=dist scripts/bundle-app.sh target/bundle notes
gh release create v1.2.3 target/dist/*
```

Each run adds its build to the folder and its line to `SHA256SUMS`, so a
release can gather the Mac and Linux builds made on each system. On macOS
the archive is a zip of the `.app` (`universal-apple-darwin` when its binary
holds both architectures, built with `lipo`); on Linux a `.tar.gz` of the
prefix.

To release on each tag pushed, a workflow like this one is enough (an app
on the library; for an app package, check out Moonframe beside it and run
`just release-app` instead). Each system builds its archive; the last job
writes `SHA256SUMS` over all of them and publishes the release:

```yaml
# .github/workflows/release.yml
name: Release
on:
  push:
    tags: ["v*"]
permissions: {}
jobs:
  build:
    strategy:
      matrix:
        os: [macos-15, ubuntu-24.04]
    runs-on: ${{ matrix.os }}
    permissions:
      contents: read
    steps:
      - uses: actions/checkout@v4
      # Linux also needs GPUI's system packages: see Moonframe's
      # scripts/install-linux-deps.sh.
      - run: rustup target add wasm32-wasip2
      - run: cargo run --locked --release -- bundle --dist dist
      - uses: actions/upload-artifact@v4
        with:
          name: dist-${{ matrix.os }}
          path: dist/*
  release:
    needs: build
    runs-on: ubuntu-24.04
    permissions:
      contents: write
    steps:
      - uses: actions/download-artifact@v4
        with:
          pattern: dist-*
          path: dist
          merge-multiple: true
      - env:
          GH_TOKEN: ${{ github.token }}
        run: |
          cd dist && rm -f SHA256SUMS && sha256sum -- * > SHA256SUMS && cd ..
          gh release create "$GITHUB_REF_NAME" dist/* --repo "$GITHUB_REPOSITORY" --generate-notes
```

`macos-15` builds for Apple silicon only: Intel Macs find no build in that
release. For both, build each target and join the binaries with `lipo`
before bundling, as Moonframe's own `package.yml` does.

Moonframe itself releases through [releasing.md](releasing.md)'s workflow,
which publishes a disk image and the Linux and Windows archives named this
way, with `SHA256SUMS`; its Homebrew cask is marked `auto_updates`, so
`brew upgrade` leaves an app that updates itself alone.

### By hand

Any release that follows GitHub's usual path works:

1. Bump the version (`Cargo.toml`, or the manifest's `version`).
2. Tag the commit `v1.2.3` (the `v` is optional) and publish a release for
   the tag. Drafts are never offered, and pre-releases only to users who
   checked Beta Releases. Tag a beta `v1.3.0-beta.1`: semver puts it after
   `1.2.x` and before `1.3.0`, so testers move on to the final release
   once it is out.
3. Attach the builds, named for their platform:

   | Platform | Name it like | Picked by |
   | --- | --- | --- |
   | macOS | `Notes-1.2.3-universal-apple-darwin.dmg`, or a `.zip` naming the Mac (`darwin`, `macos`, `mac`) | `.dmg` first; `universal` or this Mac's architecture (`aarch64`/`arm64`, `x86_64`) |
   | Linux | `Notes-1.2.3-x86_64-unknown-linux-gnu.tar.gz`, `.AppImage` | `linux` and the architecture |
   | Windows | `Notes-1.2.3-x86_64-pc-windows-msvc.zip`, `.msi` | `windows`/`msvc` and the architecture |

   A build naming only another architecture is never picked.
4. Attach `SHA256SUMS` (`sha256sum * > SHA256SUMS`): required for in-place
   **Install and Relaunch** updates; a release without `SHA256SUMS` falls back
   to **Download**, and a download that does not match its line is refused.

The disk image must hold the `.app` at its top, with the same bundle id as
the running one (`dev.moonframe.app.NAME` for a profile's bundle) and a
signature `codesign --verify` accepts. When the running app is signed with
a Developer ID, the update must be signed by the same team: an update from
anyone else, or one signed ad hoc, is refused. An app signed ad hoc names no
signer to hold its updates to, so for it the checksum and bundle id are the
only checks: sign apps others download with a Developer ID (Gatekeeper
wants that and notarization anyway).
The app's folder must be writable by the user for the swap; when it is
not, the release's page opens instead.
