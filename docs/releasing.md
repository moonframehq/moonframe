# Releasing

## Workflows

| Workflow | Runs on | Does |
| --- | --- | --- |
| `ci.yml` | every pull request, pushes to `main` | only what the changed files can affect (a `Changes` job decides; a website- or docs-only change runs no build): zizmor on the workflows; formatting, `Cargo.lock`, Luau types (the app and the examples) and WebAssembly (WASM) providers; clippy, tests, the headless `--check` of the app and every example app, and the component catalogue on macOS, Linux x86_64/ARM64 and Windows x86_64 |
| `package.yml` | pull requests touching packaging (macOS only with the `package-macos` label), each release | optimized builds and the unsigned packages for every platform, each checked headlessly against the app it ships |
| `supply-chain.yml` | dependency changes, weekly | cargo-deny: advisories, bans, licenses, sources; advisories for the WASM providers' own lockfiles |
| `release.yml` | every merge to `main`, `just release` | the release of Moonframe, below |
| `release-apps.yml` | every merge to `main`, `just release` | the releases of one app or product alone, and of every app on a new Moonframe: finds which, and calls the next three |
| `release-app.yml` | called by `release-apps.yml` | [one app](#one-app-alone), on the Moonframe in production |
| `release-bundled-apps.yml` | called by `release-apps.yml` | [every app](#apps), on the Moonframe in production |
| `release-product.yml` | called by `release-apps.yml` | one product of `apps/` |
| `publish-apps.yml` | called by `release-bundled-apps.yml` and `release-app.yml` | signs, attests, publishes and promotes the apps they packaged |

Every action is pinned to a commit SHA (Dependabot moves them, after a
seven-day cooldown), every job declares the permissions it needs and no
more, checkouts never keep credentials, and no job that feeds a release uses
a cache. `just audit` runs the same zizmor, actionlint and cargo-deny checks
locally.

## How a merge is released

Every merge to `main` is released, with nothing to run or bump:

- **Moonframe** and every app bundled on it (Simple, Folio and the others, see
  [Apps](#apps)), when anything of its own changed since its last release;
- **one of those apps, alone**, when its own files changed since it last went
  out, in minutes and without waiting for Moonframe's release
  ([below](#one-app-alone));
- **each product** of `apps/` whose own files changed since its last release
  (see [monorepo.md](monorepo.md#releases)).

A merge that changes neither, such as one to the docs, releases nothing.

Each goes out as a **beta**, a GitHub prerelease that only apps set to
**Include Beta Releases** are offered, and is **promoted** to production right
after: the same files, no longer marked a prerelease. The project is early and
wants no separate stable releases. To hold betas back later, remove the
`Promote it to production` steps from `release.yml`, `publish-apps.yml` and
`release-product.yml`; Homebrew follows them.

The version is the first two numbers of the one in `Cargo.toml`, and the run
number of `release.yml` as the third: `1.11.0` there goes out as `1.11.57`.
`scripts/release/stamp-version.py` writes it into the manifests and
`Cargo.lock` of each build's checkout, never into a commit. Raise the second
number for a milestone. An app or product released alone takes the number of
`release.yml`'s run for the same commit, so all of them count together.

Only merges by the release owner start one; anyone else's ship with the
owner's next. Moonframe has one release at a time, never cancelled, and so has
each app, each product, and the bundled apps together; none waits for another's,
but the bundled apps for the Moonframe they go on. Of the merges that land
meanwhile only the newest waits, and its release ships what they all changed.

Moonframe's workflow:

1. runs zizmor on the workflows, and, in the same job, compares the commit with the last tags to find
   what to release;
2. builds Moonframe's packages (`package.yml`) and the CycloneDX SBOMs, on hosted runners only: CI runs on
   [our own machines](self-hosted-runners.md) too, so nothing it built is
   shipped;
3. meanwhile waits for CI's checks of Moonframe to pass on that same commit
   (its **Moonframe passed** job): nothing is signed or published before. Its
   tests on ARM Linux and Windows (`checks-slow`) and the products' own take
   most of an hour, so only the products wait for those. Moonframe can ship from
   a commit where one of them fails: `main` turns red, and the fix is the next
   release. CI takes `main`'s commits one at a time up to that job, and those
   slow tests run beside the next commit's. When CI failed, or a newer merge took its place, the run
   cancels itself, and the next one ships both (CI that passes only when re-run
   is released by the next merge, or `just release`);
4. signs the app with the Developer ID, notarizes and staples it, and builds
   the disk image around it, signed, notarized and stapled too; and signs
   the Windows executable with Authenticode (each when its signing is set
   up, see below);
5. writes `SHA256SUMS`, signs every file with Sigstore (keyless, as this
   workflow), and records GitHub attestations of SLSA build provenance and
   of the SBOM for every file;
6. verifies all of that as a user would, creates the tag and a draft release
   with generated notes, checks the uploaded files against `SHA256SUMS`, and
   publishes it as a beta;
7. promotes it in that same job, as one of its own waited minutes for a runner
   to do seconds of work, and points the Homebrew cask, `Casks/moonframe.rb` in
   [moonframehq/homebrew-tap](https://github.com/moonframehq/homebrew-tap), at the
   published disk image (only for a notarized disk image).

Once Moonframe is out, `release-apps.yml` packages every bundled app on it and
does the same for them: their own release, `apps-v<version>`, and their casks.
That takes the better part of an hour, and is no part of `release.yml`, whose
next release waits for the last to end.

When a run fails, re-run its failed jobs, unless a newer release is out: an
older one never replaces it, and stays a beta. One that is out but could not be
promoted, after three tries, is promoted by hand: `gh release edit TAG
--prerelease=false --latest` (`--latest=false` for an app or a product). The next merge also releases
whatever is not in production yet, but for the bundled apps: re-run the failed
jobs of their `release-apps.yml` run, or let the next Moonframe bring them. `just release`, on an up-to-date, clean checkout
of `main`, starts a new run for its HEAD.

Only the signing, attesting and publishing jobs enter the `release`
environment. Only the `homebrew` jobs enter the `homebrew`
environment, which holds `HOMEBREW_TAP_SSH_KEY`: the private half of a
deploy key with write access to moonframehq/homebrew-tap and nothing else. Protect it (Settings → Environments) so it only accepts
`main`, and add yourself as a required reviewer if releases should wait for
an approval.

## What a release contains

| File | For |
| --- | --- |
| `Moonframe-<v>-universal-apple-darwin.dmg` | macOS 13+, Apple Silicon and Intel: drag Moonframe onto the Applications shortcut |
| `Moonframe-<v>-{x86_64,aarch64}-unknown-linux-gnu.tar.gz` | Linux: run `moonframe` from the unpacked folder |
| `Moonframe-<v>-x86_64-pc-windows-msvc-setup.exe` | Windows: per-user Inno Setup installer (no admin required) |
| `Moonframe-<v>-x86_64-pc-windows-msvc.zip` | Windows: portable archive; run `moonframe.exe` from the unpacked folder |
| `Moonframe-<v>.cdx.json`, `Moonframe-<v>-provider-*.cdx.json` | the SBOMs of the executable and of each prebuilt WASM provider |
| `moonframe-player-<version>-universal-apple-darwin` | what Simple's bundle makes Mac apps from ([`scripts/player_kit.py`](../scripts/player_kit.py)), signed once inside it |
| `moonframe-schedulerd-<version>-<target>` | the [scheduler](scheduler.md#on-another-computer) alone, for Linux (static) and macOS on both processors: the app installs it on the user's other computers |
| `SHA256SUMS` | the checksum of every file above |
| `*.sigstore.json` | the Sigstore bundle of each file |

The Linux and Windows folders hold the executable with the built-in app
beside it in `app/`, where the executable looks for it.

## Apps

A Luau app in `apps/` or `examples/` ships on its own, so nobody needs Moonframe or a checkout
to run it, when its `moonframe.toml` has a `[release]` table:

```toml
[release]
cask        = "moonframe-folio"
description = "Quiet markdown writing app with focus and typewriter modes"
```

Only real apps ship, not ones on sample data or a scripted agent. A released
app must run with nothing else installed, so `scripts/release/apps.py` refuses
one with a process provider that needs anything but a shell: `--check` passes
without a provider's runtime. git and any agent an app drives are the user's.
A provider behind one optional tool can be named in `optional = ["media"]`;
the rest of the app must work without its runtime, and its page says what
the tool needs. An app that can't work on Windows says `windows = false`, and
ships for macOS and Linux only.

A bundle is the release's executable and the app's files, so
`scripts/release/package-apps.sh` makes them all without building
Moonframe again, and loads each headlessly with a user folder (without one,
a bundle's check loads the built-in app, whatever the bundle holds). Every app
is released with Moonframe, at its version, and [alone](#one-app-alone) when only
the app changed.

The apps have a release of their own, `apps-v<version>`, never marked latest:
Check for Updates takes a release's assets for the running app's, so
Moonframe's must hold only Moonframe. It holds, for each app:

| File | For |
| --- | --- |
| `<Title>-<v>-universal-apple-darwin.dmg` | macOS 13+, Apple Silicon and Intel: drag the app onto Applications |
| `<Title>-<v>-{x86_64,aarch64}-unknown-linux-gnu.tar.gz` | Linux: a prefix, with `bin/moonframe-<name>` |
| `<Title>-<v>-x86_64-pc-windows-msvc-setup.exe` | Windows: per-user Inno Setup installer |
| `<Title>-<v>-x86_64-pc-windows-msvc.zip` | Windows: portable archive; run `<Title>.exe` from the unpacked `<Title>` folder |

and `SHA256SUMS` and the Sigstore bundles, as above. The Windows folder is
Moonframe's Windows executable, renamed, with the built-in app in `app/` and
the app and its packages in `bundle/` beside it, where it looks for them. Both
the executable and the setup installer are signed with Authenticode
(`sign-windows` in `publish-apps.yml`), when that signing is set up.
`scripts/release/released-app.sh` makes them all from Moonframe's published
packages, whose attestations it verifies, and the commit that was released, so
a broken app never holds up Moonframe; it does fail a pull request. One that
breaks here holds back the others' release until it is fixed and the next
Moonframe is out.

`brew install moonframehq/tap/moonframe-folio` installs an app. Its cask comes
from `homebrew/Casks/app.rb`, by `scripts/release/render-app-casks.py`. The
`moonframe-` prefix is because `lantern`, `ledger` and others are taken in
Homebrew. It links no command, as every bundle's executable has one name, and
is marked `auto_updates true` since each app updates itself from its GitHub
releases, `apps-v*` and its own.

`just package-apps` builds this Mac's locally.

### One app alone

A merge that changes an app's own files, or those of a package or plugin it
names in `requires` and `plugins`, releases that app as `<name>-v<version>`,
such as `simple-v1.11.60`. It is put on the Moonframe already in production:
`scripts/release/released-app.sh` downloads Moonframe's published package,
verifies its attestation, and bundles the app with that executable and built-in
app, so no part of Moonframe is built and only the app's own WASM providers are
compiled. The app states its version itself, as the executable is older.

It does not wait for `main`'s CI. The release checks the app's types against
that Moonframe's, loads it on it, and installs each plugin it offers, before anything is packaged; each package
is then loaded on its own platform. An app that uses something of Moonframe's
not released yet fails that check, and goes out with Moonframe's next release,
which holds every app. So does one that a merge since that Moonframe changed
together with Moonframe's own code (`waits` in `scripts/ci/release_plan.py`):
it may well load on the older one, with half of the change missing. If Moonframe has nothing new to release, the failure is
the app's, and the run fails.

Check for Updates and the site's download links take the newest of an app's two
kinds of release. Copies up to 1.11.56 know only `apps-v*`, and catch up
with Moonframe's next release. An app's cask is left alone when the tap already
has a newer one.

To try it for this machine: `GH_TOKEN=$(gh auth token)
scripts/release/released-app.sh package simple 1.11.99 target/dist`, with every
tag fetched.

## Verifying a download

```sh
sha256sum --check --ignore-missing SHA256SUMS
gh attestation verify Moonframe-<v>-universal-apple-darwin.dmg --repo moonframehq/moonframe
cosign verify-blob Moonframe-<v>-universal-apple-darwin.dmg \
  --bundle Moonframe-<v>-universal-apple-darwin.dmg.sigstore.json \
  --certificate-identity https://github.com/moonframehq/moonframe/.github/workflows/release.yml@refs/heads/main \
  --certificate-oidc-issuer https://token.actions.githubusercontent.com
```

An app's identity ends in `publish-apps.yml` instead of `release.yml`, but for
the oldest, from before that workflow.

## Reading a crash report

What ships is stripped, so a release's crash reports list addresses instead
of functions. `scripts/release/split-symbols.sh` splits the symbols off each
build before it is packaged, and the run that built it keeps them for 90 days
as `symbols-*` artifacts: a `.dSYM` for each macOS architecture, a `.debug`
for each Linux one and a `.pdb` for Windows. Download those of the report's
version and architecture, and name its functions:

    gh run download RUN_ID -n symbols-aarch64-apple-darwin
    scripts/release/symbolicate.py REPORT moonframe-aarch64-apple-darwin.dSYM

The products' are `symbols-APP-RUNNER`, such as `symbols-moonmail-macos-15`.
A Windows report takes a debugger, such as WinDbg, with the `.pdb`. Symbols
gone after 90 days cannot be made again exactly: download the ones to keep.

## Setting up macOS signing

Without it, releases still publish, but the disk image's app is signed ad
hoc: Gatekeeper refuses to open it until the user allows it in System
Settings → Privacy & Security. To sign and notarize, add to the `release`
environment:

| Name | Kind | Value |
| --- | --- | --- |
| `MACOS_SIGNING_IDENTITY` | variable | `Developer ID Application: Name (TEAMID)`; setting it turns signing on, and has the app keep sign-ins in the Keychain rather than a private file |
| `MACOS_CERTIFICATE_P12_BASE64` | secret | the Developer ID Application certificate and key, exported as .p12, base64 |
| `MACOS_CERTIFICATE_PASSWORD` | secret | that .p12's password |
| `APPLE_API_KEY_ID` | variable | an App Store Connect API key's ID, for notarization |
| `APPLE_API_ISSUER_ID` | variable | its issuer ID |
| `APPLE_API_PRIVATE_KEY` | secret | its `.p8` contents |

`MACOS_SIGNING_IDENTITY` is read outside the environment too, to decide
whether to sign, so set it as a repository variable as well.

Every disk image, Moonframe's, its apps' and the products', opens on the same
laid-out window: the app on a coloured pennant pointing at an Applications
shortcut, no toolbar, and the app's icon on the volume.
`scripts/release/make-dmg.sh` builds it with dmgbuild, pinned by hash in
`assets/macos/dmg/requirements.txt` and installed as wheels into a throwaway
virtualenv, because only a layout written against the volume being built
keeps its background. The window is `assets/macos/dmg/settings.py`;
`scripts/draw-dmg-background.swift` draws the background for each app from
its name and icon, on a panel the icon's edge stands out on. To choose an
app's panel yourself, add it to `chosen` there.

The app runs under the hardened runtime with the entitlements in
`assets/macos/Moonframe.entitlements`: wasmtime compiles the WASM providers
to executable memory, which the hardened runtime otherwise refuses.

## Setting up Windows signing

Without it, the zip's `moonframe.exe` is unsigned and SmartScreen warns on
first launch. It is signed with Azure Artifact Signing, under the publisher
`Fabien Penso`, by the account and certificate profile every one of the
author's apps shares. There is no key, certificate or secret to store: the
`sign-windows` job (and `publish-apps.yml`'s, for the apps' executables)
exchanges the `release` environment's GitHub OIDC token
for an Azure token as the `moonframe-signing` app registration, whose
federated credential trusts only
`repo:moonframehq@351295873/moonframe@1441198486:environment:release` (GitHub
names the owner and repository with their ids too, so a rename or transfer
needs a new credential) and which holds the *Artifact Signing Certificate Profile Signer* role on
that profile. Add to the `release` environment, all as variables:

| Name | Value |
| --- | --- |
| `AZURE_CLIENT_ID` | the `moonframe-signing` app registration's application ID |
| `AZURE_TENANT_ID` | its tenant |
| `AZURE_SUBSCRIPTION_ID` | the subscription holding the signing account |
| `ARTIFACT_SIGNING_ENDPOINT` | the signing account's regional endpoint |
| `ARTIFACT_SIGNING_ACCOUNT` | the signing account |
| `ARTIFACT_SIGNING_PROFILE` | the certificate profile |

and, as a repository variable (setting it turns signing on),
`WINDOWS_SIGNING_SUBJECT`: the certificate's exact subject, which the job
requires of every signature, with a timestamp, before it zips the folder
again.

When the publisher's identity validation in Azure expires, signing fails
until it is renewed (Artifact Signing account → Identity validations).

## Homebrew

`brew install moonframehq/tap/moonframe` installs the disk image's app and links
its `moonframe` command. The cask is `homebrew/Casks/moonframe.rb` here,
with the version and checksum left as `@VERSION@` and `@SHA256@`:
`scripts/release/render-cask.sh` fills them in from the published disk
image, and `scripts/release/update-homebrew.sh` commits the result to the
tap. It refuses to go back to an older version or to change one already
there, and it never runs the tap's Ruby. Do not edit the tap's copy by hand:
the next release overwrites it.

To replace the deploy key, generate a new one, add its public half to
moonframehq/homebrew-tap (Settings → Deploy keys, with write access), set the
private half as the `homebrew` environment's `HOMEBREW_TAP_SSH_KEY`, and
delete the old key.
