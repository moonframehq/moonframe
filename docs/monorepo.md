# Building Moonframe products

The framework lives in `crates/`. The built-in profile and its shared components
live in `app/`. Keep small profiles and sample hosts in `examples/`. A product
under `apps/` owns its binary, features, version, packaging and justfile.

Everything is one Cargo workspace, with one `Cargo.lock` and one `target/`.
Dependency versions live in the root `Cargo.toml`. A crate that needs more of
a dependency's features asks for them itself, so they stay out of the others.
Name the crates to build: `cargo test -p 'moonmap*'` runs an app's tests from
any folder. Cargo joins the features of all the crates it builds together, so
`--workspace` mixes the apps' into the framework's. `just lint` and `just test`
leave the apps out, and `just product NAME test` checks one. The Wasm
providers, the FFmpeg engines, Chorus's Matrix provider and `meridian/river`
stay workspaces of their own.

## Run, test or build one app

Use Python 3.11 or later, just, jq, rustup and the platform prerequisites in the
[README](../README.md). The root toolchain also applies inside the apps.
From the repository root run any of the following.

```sh
just product moonmap                   # run the app
just product moonbase ui               # load headlessly, including Luau types on macOS
just product moonmux test              # test on this machine
just build-app msgvault                # locked release build in target/release
just product moonmail package          # macOS archive in apps/moonmail/dist
just product moonmail run-read-only    # forward an app-specific recipe
just check-apps                        # all five on macOS
just app sonora                        # example profile
```

For all app-specific options, run `just --list` in the app directory.
The macOS packaging recipe builds both architectures except for Moonmail,
which packages the local Mac build. Moonmail's local bundle can include a
configured Google desktop client. Review the contents before sharing it.

MoonSwift has its own Swift package and Xcode project. From
`runtimes/moonswift/`, use `just test`, `just check-examples` or `just ios-build`.
The recipes stage components from `../../app/components/` and use the shared
`../../conformance/` suite. Run `just components-sync` first if invoking SwiftPM
directly.

[MoonKotlin](../runtimes/moonkotlin) runs Sheprd's Luau component kit on
Android. Run `just kotlin-test` for real VM tests on the host, or
`just kotlin-build` for the Android library. It shares MoonSwift's vendored
Luau sources and uses its own kit and recorded fixtures.

The **Products** workflow runs a single app on one supported runner or all
of its runners. It uploads binaries and unsigned packages as run artifacts.
For example, after the workflow reaches the default branch, run

```sh
gh workflow run products.yml --ref main -f app=moonmap -f task=build -f runner=macos-15
```

Choose `build`, `test` or `package`. Moonmail supports macOS and Linux x64
for checks and macOS for packaging. The other apps also support Linux ARM64
and Windows x64. Builds can be requested independently of publishing.

## CI selection

```sh
just ci-plan                          # local changes since origin/main, including new files
just ci-plan --base main
just ci-plan apps/moonmux/app/main.luau
just ci-plan crates/moonframe-notes/src/lib.rs
just ci-plan --all
just test-ci-plan
just ci-replay                        # needs gh access to the last 100 merged PRs
```

Use **CI passed** for branch protection. The planner and final gate always
run. The gate checks that every selected job succeeded, including reusable
workflows. An unexpected skip fails the gate.

| Change | Expected coverage |
| --- | --- |
| Plain documentation | Planner and gate |
| Product Luau | Load the changed product and check types where available |
| Product Rust | That product's platform matrix and relevant feature checks |
| Shared Rust | Framework tests and one job loading the affected apps, selected from the crates and features they build |
| Shared components | Catalogue, profiles, product loads and MoonSwift |
| Shared native Luau VM | MoonSwift and MoonKotlin |
| Kotlin runtime | Host VM tests and Android library build |
| Kotlin tests or fixtures only | Host VM tests |
| Example UI | Changed profiles on one Linux runner |
| Packaging | Relevant product or framework packages and platform families |
| Dependency manifests or locks | Relevant advisory checks alongside applicable builds |

Mixed changes take the union. Full tests for a product replace its headless
job. The headless job shares compiled dependencies across affected apps.
Nightly CI runs the full test matrix. Weekly supply-chain checks cover
unchanged dependencies. Ordinary CI never signs, publishes or sends messages
through live mail accounts. Live provider probes stay in their original repo.

PR selection uses the event's base and head revisions and considers both sides
of renames. Pushes compare with the last successful main ancestor so a failed
or superseded run cannot hide changes. Unknown paths, comparisons at the
300-file API limit and missing baselines select broad coverage. API failures
fail the planner. Replay counts the historical duration of jobs removed, with
no estimate for new jobs or cache effects.

When adding a product, register its runners in [plan.py](../scripts/ci/plan.py),
provide its local recipes, and test the selection in
[test_plan.py](../scripts/ci/test_plan.py). Keep the root `Cargo.lock` current
when changing shared crate versions or dependencies. Check the app with
`--locked` before committing the change.

## Releases

The framework keeps its own release workflow. A product's version
is the one all its crates under `apps/<name>` state. Published clients still look for releases in
`moonframehq/<name>`. Keep those repositories available and writable.

Before enabling product publication, configure the protected `release`
environment in Moonframe with `PRODUCT_RELEASE_TOKEN` scoped to write
contents in the destination repositories. Arrange to mirror the exact
Moonframe release commit to a separate ref in the destination repository.
The workflow checks this prerequisite and does not push a mirror, change
the default branch or archive a repository. Retire any old tag-triggered release
workflow before cutover to prevent duplicate publication. The hosted Moonmail
package omits the optional Google desktop client. Confirm signing variables and
credentials in [release-product.yml](../.github/workflows/release-product.yml)
before shipping. Without the corresponding signing variables the macOS
and Windows packages lack platform signing. Moonmail uses an ad hoc Mac
signature.

Releases are automatic: when CI passes on a main commit that changed
files under `apps/<name>/`, [release-products.yml](../.github/workflows/release-products.yml)
releases each such app whose version has no `v<version>` tag yet in
`moonframehq/<name>`. Bump the version in the same pull request to ship a
change; without a bump the run only leaves a notice. Each app goes through
[release-product.yml](../.github/workflows/release-product.yml): a macOS
`.dmg`, a Windows `.zip` and setup `.exe`, and Linux `.tar.gz` archives.

To release by hand, for example after a push the automatic run missed,
the release owner can run `just release-product moonmap` from a checkout of
main's HEAD. This dispatches the same **publishing** workflow. It checks the
revision, packages one product, creates checksums, Sigstore bundles and
provenance, verifies the draft downloads, then publishes the product's own
version tag.

## Verification

For releases from this workflow, download the desired archive, its
`.sigstore.json` bundle and `SHA256SUMS`. Set `FILE` to the archive filename
and `SHA` to the full Moonframe commit linked from the release.

```sh
sha256sum --check --ignore-missing SHA256SUMS
cosign verify-blob --bundle "$FILE.sigstore.json" \
  --certificate-identity https://github.com/moonframehq/moonframe/.github/workflows/release-product.yml@refs/heads/main \
  --certificate-oidc-issuer https://token.actions.githubusercontent.com "$FILE"
gh attestation verify "$FILE" --repo moonframehq/moonframe \
  --signer-workflow moonframehq/moonframe/.github/workflows/release-product.yml \
  --source-ref refs/heads/main --source-digest "$SHA"
```

## Source history

Each app and MoonSwift carries the history reachable from its upstream
revision below. MoonKotlin carries the history of Sheprd's Android Luau
engine, component kit and Gradle build inputs. A separate merge for each
directory joins its history to Moonframe. The integration changes follow
those merges.

Use the paths in this checkout to inspect earlier changes, for example

```sh
git log --follow -- apps/moonmail/crates/moonmail-app/src/linux_menu.rs
git blame apps/moonmux/src/main.rs
git log -- runtimes/moonkotlin/design/components/kit.luau
```

Prefixing the paths changes commit IDs. The imported commits retain their
authors, committers, timestamps and messages. Use the original repositories
for the original hashes, signatures, tags and branches outside these histories.
The links below identify the exact revisions used for the import.

- [apps/moonmap](../apps/moonmap) from [8280bf610851](https://github.com/moonframehq/moonmap/commit/8280bf6108517ef01cb571c0caa154d1584774d2)
- [apps/moonbase](../apps/moonbase) from [36de8cdfd76f](https://github.com/moonframehq/moonbase/commit/36de8cdfd76fbdc84484a7f2f3d11cdfb5ffd011)
- [apps/moonmail](../apps/moonmail) from [7a263bc7df9e](https://github.com/moonframehq/moonmail/commit/7a263bc7df9e30ae168117c8dc461bca2ba7c03c)
- [apps/moonmux](../apps/moonmux) from [6f0c46ab14c5](https://github.com/moonframehq/moonmux/commit/6f0c46ab14c51012b642fb3ba5feb22641a80356)
- [apps/msgvault](../apps/msgvault) from [bfd23215c621](https://github.com/moonframehq/msgvault/commit/bfd23215c621c067f93a8f8e0a4a98439a01484c)
- [runtimes/moonswift](../runtimes/moonswift) from [dcf48f596866](https://github.com/moonframehq/moonswift/commit/dcf48f5968668e66476c8ba009b2aacfbeb346b0)
- [runtimes/moonkotlin](../runtimes/moonkotlin) from Sheprd [dac82b02492a](https://github.com/sheprd-labs/sheprd/commit/dac82b02492ae5b2c191093efe1e68bf084683a5) (Android `core-luau` and `design/components`)
