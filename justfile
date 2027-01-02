default:
    @just --list

# rustfmt.toml uses unstable options, so formatting runs on nightly while
# builds, clippy and tests use the stable rust-toolchain.toml.
nightly_toolchain := "nightly-2026-06-20"

# Open the window on the built-in app folder, with ~/.config/moonframe
# over it; it reloads as either changes.
run dir="app":
    cargo run --release -p moonframe-app -- {{dir}}

# Open the example app built on the library (examples/host): its own
# binary, with Rust views and a native provider.
run-host:
    cargo run --release -p moonframe-host-example

# Load every module headlessly, ~/.config/moonframe included, and report
# problems; run after each edit.
check dir="app":
    cargo run --quiet --release -p moonframe-app -- --check {{dir}}

# The same for the built-in app alone, whatever ~/.config holds.
check-builtin dir="app":
    cargo run --quiet --release -p moonframe-app -- --check --no-user {{dir}}

# Load the Luau apps in apps/ and examples/ headlessly, each as a profile in a
# throwaway user folder, and type-check their Luau.
check-examples:
    cargo build --quiet --release -p moonframe-app -p moonframe-host-example -p moonframe-portable-example --features moonframe-app/moondata
    scripts/check-examples.sh target/release/moonframe target/release/host-example target/release/portable-example
    just types-apps

# Type-check the Luau of examples/ and of the Luau apps in apps/.
types-apps:
    #!/usr/bin/env bash
    set -euo pipefail
    just types examples
    folders=$(python3 -B scripts/profiles.py apps)
    for folder in $folders apps/simple-player; do just types "$folder"; done

# Open the demo gallery (examples/demo): every example app as a picture; a
# click opens one as a window of its own, any number at once, each with the
# Send feedback `?` to have an agent fix it. Profiles go in a user folder of
# their own (USER), so yours stays as it is.
demo user="~/.local/share/moonframe/demo":
    #!/usr/bin/env bash
    set -euo pipefail
    user="{{user}}"
    user="${user/#\~/$HOME}"
    cargo build --quiet --release -p moonframe-app --features moondata
    bin=target/release/moonframe
    if ! grep -qs "url = \"$PWD/examples/demo\"" "$user/profiles/demo/packages.toml"; then
        "$bin" --user "$user" app remove demo --force >/dev/null 2>&1 || true
        "$bin" --user "$user" app link examples/demo --yes >/dev/null
    fi
    exec "$bin" --user "$user" --profile demo

# List the Luau apps in apps/ and examples/, or open one by name as a window of its own (`just app
# pilot`), in the user folder the gallery uses. Anything after the name goes to
# the app (`just app pilot --check`). MOONFRAME_USER names another folder.
app name="" *args:
    #!/usr/bin/env bash
    set -euo pipefail
    list() { python3 -B scripts/profiles.py titles; }
    name="{{name}}"
    if [ -z "$name" ]; then
        echo "Open one with: just app NAME"
        list
        exit
    fi
    if ! folder=$(python3 -B scripts/profiles.py find "$name"); then
        echo "These are:" >&2
        list >&2
        exit 1
    fi
    user="${MOONFRAME_USER:-$HOME/.local/share/moonframe/demo}"
    build=(--release -p moonframe-app)
    if [ "$name" = studio ] || [ "$name" = demo ]; then
        build+=(--features moondata)
    fi
    echo "Building Moonframe for $name..." >&2
    cargo build "${build[@]}"
    bin=target/release/moonframe
    if ! grep -qs "url = \"$PWD/$folder\"" "$user/profiles/$name/packages.toml"; then
        echo "Linking $folder..." >&2
        "$bin" --user "$user" app remove "$name" --force >/dev/null 2>&1 || true
        "$bin" --user "$user" app link "$folder" --yes >/dev/null
    fi
    echo "Running Moonframe with profile $name..." >&2
    exec "$bin" --user "$user" --profile "$name" {{args}}

# Open Pilot, the pi coding agent app: `just app pilot`.
pilot: (app "pilot")

# Pilot's providers end to end, on the real pi and a mock model: `cargo test`
# leaves these out, as CI has no pi.
test-pilot:
    cargo test --locked -p moonframe-pi -- --include-ignored

# The media engine (crates/moonframe-media/engine), which links FFmpeg and so
# builds on its own: `brew install ffmpeg@7 pkg-config` first (its bindings
# don't build with 8 or later; a Homebrew 7, 6 or 5 is found). The `media`
# provider builds it by itself in a checkout; this is for trying it.
media-engine:
    #!/usr/bin/env bash
    set -euo pipefail
    eval "$(scripts/media-ffmpeg.sh)"
    cargo build --locked --release --manifest-path crates/moonframe-media/engine/Cargo.toml

# The engine's lint and tests, on files the `ffmpeg` command makes: `cargo
# test` leaves it out, as CI has no FFmpeg.
test-media:
    #!/usr/bin/env bash
    set -euo pipefail
    eval "$(scripts/media-ffmpeg.sh)"
    cargo clippy --locked --all-targets --manifest-path crates/moonframe-media/engine/Cargo.toml -- -D warnings
    cargo test --locked --release --manifest-path crates/moonframe-media/engine/Cargo.toml
    cargo test --locked -p moonframe-media --features native -- --include-ignored

# Time what looking for another app's wiki run costs on a vault of 1,000 notes.
notes-lockbench:
    cargo test --locked --release -p moonframe-notes --all-features --lib two_apps_bench -- --ignored --nocapture

# What a disk map costs while its folder is measured again: telling it, and
# drawing it. DISKBENCH_ROOT for a folder of yours, which is only read.
diskbench:
    cargo test --locked --release -p moonframe-diskmap diskbench -- --ignored --nocapture

# Measure native listings, previews and real Cabinet Luau selections (100 to 100k files).
finderbench:
    cargo test --locked --release -p moonframe-fs finderbench -- --ignored --nocapture

# Time a fast wheel over a `ui.machine` you control: the commands it runs in
# the guest, and how long the guest goes on scrolling after it.
wheelbench:
    cargo test --locked --release -p moonframe --features machine --lib wheelbench -- --ignored --nocapture

# Time decoding a frame of a `ui.machine` at the sizes it is drawn at. Set
# MACHINEBENCH_PNG to a real `sheprd machine screenshot` for one of yours.
machinebench:
    cargo test --locked --release -p moonframe --features machine --lib machinebench -- --ignored --nocapture

# Thumbnail engine, serial vs parallel (real Engine): `compare` for numbers,
# `live` and `replay` for the eye. See scripts/thumbbench/README.md.
thumbbench *args:
    python3 -B scripts/thumbbench/run.py {{args}}

# Replay Cabinet's spatial trace and measure native thumbnail demand, not display time.
atlasbench:
    cargo test --locked --release -p moonframe-fs listing::atlas::
    cargo test --locked --release -p moonframe-fs atlasbench -- --ignored --nocapture --test-threads=1

# Time switching between ten tabs of live terminals, each frame against
# 120 Hz (examples/tabbench). The window must be on screen: pass
# --foreground, or run it in a VM; `-- --help` lists the options.
tabbench *args:
    cargo build --quiet --release -p moonframe-app --features profiler
    python3 -B scripts/tabbench.py {{args}}

# Simple's frames while several chats answer next to each other, each frame
# against 120 Hz. `--app DIR` times another checkout's Simple with this build.
# The window must be on screen, as for tabbench; `-- --help` lists the options.
layoutbench *args:
    cargo build --quiet --release -p moonframe-app --features profiler
    python3 -B scripts/layoutbench.py {{args}}

# What apps cost while nobody touches them: frames, slow frames and CPU of
# each idle (`app` for the starter, example names, or --all).
idlebench *args:
    cargo build --quiet --release -p moonframe-app --features profiler
    python3 -B scripts/idlebench.py {{args}}

# What an app's Luau views cost per message, publication and frame, as
# medians over several launches; run on both versions of a view change.
viewbench *args:
    cargo build --quiet --release -p moonframe-app
    python3 -B scripts/viewbench.py {{args}}

# What a key costs in a full Forum (examples/plugins/forum), without a window;
# `--before DIR` times another checkout's in turns with this one.
forumbench *args:
    cargo build --quiet --release -p moonframe-app
    python3 -B scripts/forumbench.py {{args}}

# How long Simple takes to open with many chat windows kept, as medians over
# several launches; `--before BINARY` runs another build alternately.
startbench *args:
    cargo build --quiet --release -p moonframe-app
    python3 -B scripts/startbench.py {{args}}

# Browse reusable patterns in their own app, alongside the app being built.
patterns:
    python3 scripts/patterns-data.py
    cargo run --quiet --release -p moonframe-app --bin moonframe-patterns --no-default-features --features patterns -- --dev

# Fail when docs.moonframe.dev's WASM guide is behind docs/wasm-providers.md.
wasm-guide-check:
    uv run -q website/tools/wasm-guide.py --check

# Validate patterns and their generated website/native catalogs.
patterns-check:
    python3 scripts/patterns-data.py --check
    cargo run --quiet --release -p moonframe-app --bin moonframe-patterns --no-default-features --features patterns -- --check --no-user
    just types patterns/app

# Export real native previews to the docs, using the app's own GPU scene.
pattern-shots:
    cargo build --quiet --release -p moonframe-app --bin moonframe-patterns --no-default-features --features pattern-capture
    python3 scripts/pattern-shots.py

# Build Moonframe.app (release binary, staged app, icon) in target/bundle.
bundle out="target/bundle":
    scripts/bundle-app.sh {{out}}

# Build a profile's app as a standalone release bundle (its title, id and
# icon; no Components… or Inspect Element) in target/bundle.
bundle-app profile out="target/bundle":
    scripts/bundle-app.sh {{out}} {{profile}}

# Run as `eval "$(just signing-env)"`, then `signed-app` for each build.
# Give this shell a `signed-app` command that asks `pass` no more.
signing-env:
    @scripts/signing-env.sh
    @echo "Loaded. Build with: signed-app [NAME]. Close this shell when done." >&2

# In target/signed, its certificate from `pass` (scripts/signed-app.sh).
# A profile's app signed with your Developer ID, so it can use the Keychain.
signed-app profile="simple":
    scripts/signed-app.sh {{quote(profile)}}

# App-specific native features and only the Luau/provider dependency closure.
bundle-app-sealed profile out="target/bundle":
    scripts/bundle-app.sh "{{out}}" "{{profile}}" --sealed

# The same from an app folder with local requirements, without installing it.
bundle-sealed app out="target/bundle":
    python3 scripts/bundle_sealed.py --app "{{app}}" --out "{{out}}"

# Inspect what a sealed build keeps before compiling anything.
bundle-plan app:
    python3 scripts/bundle_sealed.py --app "{{app}}" --plan

# Dependency closure, dynamic hints, overrides and resource pruning.
test-sealed-bundles:
    PYTHONDONTWRITEBYTECODE=1 python3 scripts/test_sealed_bundle.py
    PYTHONDONTWRITEBYTECODE=1 python3 scripts/test_player_kit.py

# What Simple exports Mac apps from: the player and its components, in OUT,
# for this Mac (`--universal` for both kinds). MOONFRAME_PLAYER_KIT=OUT gives
# it to a Simple run from this checkout.
player-kit out="target/player-kit" *args="":
    python3 scripts/player_kit.py build "{{out}}" {{args}}

# The player has no mods, no providers, no other feature and no other file.
check-player-kit:
    python3 scripts/player_kit.py check

# Build a profile's app and write what its GitHub release carries to DIST:
# the bundle as <Title>-<version>-<target>.zip (.tar.gz on Linux) and
# SHA256SUMS, the files Check for Updates looks for (docs/updates.md).
release-app profile dist="target/dist":
    DIST={{dist}} scripts/bundle-app.sh target/bundle {{profile}}

# Build the app and install it in /Applications, to try mods that live in
# ~/.config/moonframe against the app as users get it.
install:
    scripts/install-app.sh

# The component catalogue agents read: write the moonframe-components skill from
# app/components and crates/moonframe-core/src/catalogue/elements.md.
components dir="app":
    mkdir -p .claude/skills/moonframe-components
    cargo run --quiet --release -p moonframe-app -- --no-user --catalogue {{dir}} > target/components.md
    mv target/components.md .claude/skills/moonframe-components/SKILL.md

# Fail when the moonframe-components skill is out of date with the components.
components-check dir="app":
    cargo run --quiet --release -p moonframe-app -- --no-user --catalogue {{dir}} > target/components.md
    diff -u .claude/skills/moonframe-components/SKILL.md target/components.md

# Stage the built-in app as it ships in the bundle (Contents/Resources/app):
# wasm providers prebuilt to provider.wasm, without their sources.
stage out="target/stage/app":
    scripts/stage-app.sh {{out}}

# Build and lint every wasm provider in app/providers, as the app would
# (`just providers "examples/*"` for the example apps').
providers dir="app":
    #!/usr/bin/env bash
    set -euo pipefail
    for manifest in {{dir}}/providers/*/Cargo.toml; do
        [ -e "$manifest" ] || continue
        echo "provider: $(basename "$(dirname "$manifest")")"
        # A provider carries its own copy of the interface, to build wherever
        # its app is copied; it must stay the one the host implements.
        local="$(dirname "$manifest")/wit/provider.wit"
        if [ -e "$local" ] && ! cmp -s "$local" wit/provider.wit; then
            echo "$local differs from wit/provider.wit; copy it again" >&2
            exit 1
        fi
        cargo clippy --quiet --release --target wasm32-wasip2 --manifest-path "$manifest" --target-dir target/providers -- -D warnings
        cargo build --quiet --release --target wasm32-wasip2 --manifest-path "$manifest" --target-dir target/providers
        # A plugin's provider that has tests of its own, natively.
        if [[ $manifest == examples/plugins/* && -e $(dirname "$manifest")/src/tests.rs ]]; then
            cargo clippy --quiet --all-targets --manifest-path "$manifest" --target-dir target/providers -- -D warnings
            cargo test --quiet --manifest-path "$manifest" --target-dir target/providers
        fi
    done

# Build and lint the example apps' wasm providers.
providers-examples:
    just providers "examples/*"
    just providers "apps/*"
    cargo clippy --quiet --release --target wasm32-wasip2 --manifest-path examples/capability-provider/Cargo.toml --target-dir target/providers -- -D warnings
    cargo build --quiet --release --target wasm32-wasip2 --manifest-path examples/capability-provider/Cargo.toml --target-dir target/providers
    cargo clippy --quiet --release --target wasm32-wasip2 --manifest-path examples/desktop-provider/Cargo.toml --target-dir target/providers -- -D warnings
    cargo build --quiet --release --target wasm32-wasip2 --manifest-path examples/desktop-provider/Cargo.toml --target-dir target/providers
    cargo clippy --quiet --release --target wasm32-wasip2 --manifest-path examples/http-provider/Cargo.toml --target-dir target/providers -- -D warnings
    cargo build --quiet --release --target wasm32-wasip2 --manifest-path examples/http-provider/Cargo.toml --target-dir target/providers
    just providers "examples/plugins/*"
    cargo check --quiet --target wasm32-wasip2 --manifest-path crates/moonframe-provider/Cargo.toml --features stateful --target-dir target/providers
    # examples/portable's provider, as the wasm build its `focus` folder runs.
    just providers examples/portable/app
    just providers examples/portable/bench
    # The same SDK crates compiled in, as `Portable` links them.
    cargo clippy --quiet --manifest-path examples/capability-provider/Cargo.toml --target-dir target/providers -- -D warnings
    cargo clippy --quiet --manifest-path examples/desktop-provider/Cargo.toml --target-dir target/providers -- -D warnings
    cargo clippy --quiet --manifest-path examples/http-provider/Cargo.toml --target-dir target/providers -- -D warnings
    cargo clippy --quiet --all-targets --manifest-path examples/portable/app/providers/focus/Cargo.toml --target-dir target/providers -- -D warnings
    cargo test --quiet --manifest-path examples/portable/app/providers/focus/Cargo.toml --target-dir target/providers
    for provider in fleet issues; do cargo test --quiet --manifest-path "examples/kiln/providers/$provider/Cargo.toml" --target-dir target/providers || exit; done
    # The help desk's output against its published.json, natively.
    cargo test --quiet --manifest-path examples/helpdesk/providers/desk/Cargo.toml --target-dir target/providers
    cargo clippy --quiet --all-targets --manifest-path examples/portable/bench/providers/digest/Cargo.toml --target-dir target/providers -- -D warnings
    cargo test --quiet --manifest-path examples/portable/bench/providers/digest/Cargo.toml --target-dir target/providers
    cargo test --quiet --manifest-path crates/moonframe-provider/Cargo.toml --target-dir target/providers

# Download the pinned luau-lsp that `just types` uses (into target/tools).
setup-luau:
    scripts/setup-luau-lsp.sh

# Type each component's `use "name"` in types/moonframe.d.luau from its Props.
component-types:
    python3 -I scripts/component-types.py

# Fail when types/moonframe.d.luau's component types are out of date.
component-types-check:
    python3 -I scripts/component-types.py --check

# Type each provider's `app.<name>` and `send "provider:<name>"` in
# types/moonframe.d.luau from its types.luau.
provider-types:
    python3 -I scripts/provider-types.py

# Fail when types/moonframe.d.luau's provider types are out of date, or a
# provider's published.json does not match its types.luau.
provider-types-check:
    python3 -I scripts/test_provider_types.py
    python3 -I scripts/provider-types.py --check

# Make Simple's Commonplace plugin from the view Moonbase embeds.
commonplace-plugin:
    python3 -I scripts/commonplace-plugin.py

# Fail when the Commonplace plugin is out of date with Moonbase's embed.
commonplace-plugin-check:
    python3 -I scripts/commonplace-plugin.py --check

# Check the T3 process provider against a local HTTP fixture.
test-t3:
    python3 -I scripts/test_t3_provider.py

# The plugins' process providers: machines against a fake sheprd, footprint
# against a fake ps and the real one.
test-machines:
    python3 -I scripts/test_machines_provider.py
    python3 -I scripts/test_footprint_provider.py

# Type-check the app's Luau against types/moonframe.d.luau in strict mode;
# an app with its own typed providers, against those types too.
types dir="app":
    #!/usr/bin/env bash
    set -euo pipefail
    lsp=$(scripts/setup-luau-lsp.sh)
    python3 -I scripts/luau-types.py "$lsp" "{{dir}}"
    echo "ok: types in {{dir}}"

# Type-check plugins of examples/plugins and run the tests in their tests/
# folders, those of NAMES or all that have some. MOONFRAME is a built binary
# to run them with, in place of building one.
[positional-arguments]
test-plugins *names:
    #!/usr/bin/env bash
    set -euo pipefail
    if [ $# -eq 0 ]; then
        for tests in examples/plugins/*/tests; do
            set -- "$@" "$(basename "$(dirname "$tests")")"
        done
    fi
    dirs=()
    for name; do
        just types "examples/plugins/$name"
        dirs+=("examples/plugins/$name")
    done
    [ -n "${MOONFRAME:-}" ] || cargo build --quiet --locked -p moonframe-app
    RUST_LOG=${RUST_LOG:-error} "${MOONFRAME:-target/debug/moonframe}" --no-user mod test --shipped "${dirs[@]}"

# Capture a running window to a PNG (macOS); pass the PID of the one you started.
screenshot out="target/screenshot.png" pid="":
    scripts/screenshot.sh {{out}} {{pid}}

# The starter drawn with Rune instead of GPUI, from the same Luau.
rune *args:
    cargo run --release -p moonframe-app --no-default-features --features rune -- {{args}}

# Every component's live demo on Rune, in a window of its own.
rune-gallery:
    MOONFRAME_RUNE_GALLERY=1 cargo run --release -p moonframe-app --no-default-features --features rune

# List the same apps, or open one on Rune as a window of its own (`just
# rune-app cadence`), each a profile in the user folder the gallery uses.
# Anything after the name goes to the app (`just rune-app cadence --check`).
# MOONFRAME_USER names another folder.
rune-app name="" *args:
    #!/usr/bin/env bash
    set -euo pipefail
    list() { python3 -B scripts/profiles.py titles; }
    name="{{name}}"
    if [ -z "$name" ]; then
        echo "Open one with: just rune-app NAME"
        list
        exit
    fi
    if ! folder=$(python3 -B scripts/profiles.py find "$name"); then
        echo "These are:" >&2
        list >&2
        exit 1
    fi
    user="${MOONFRAME_USER:-$HOME/.local/share/moonframe/demo}"
    cargo build --quiet --release -p moonframe-app --no-default-features --features rune
    bin="${CARGO_TARGET_DIR:-target}/release/moonframe"
    if ! grep -qs "url = \"$PWD/$folder\"" "$user/profiles/$name/packages.toml"; then
        "$bin" --user "$user" app remove "$name" --force >/dev/null 2>&1 || true
        "$bin" --user "$user" app link "$folder" --yes >/dev/null
    fi
    exec "$bin" --user "$user" --profile "$name" {{args}}

# Lint and test the Rune build, prove it links no GPUI, and load every built-in
# module and example app on it.
rune-check:
    scripts/check-rune.sh

# Capture one component's preview page to a PNG from a background instance
# that never takes focus and is stopped afterwards (macOS).
component-shot name out="" dir="app":
    scripts/component-shot.sh {{name}} {{ if out == "" { "target/components/" + name + ".png" } else { out } }} {{dir}}

# check, render (headless PNGs, light and dark), page (--open in Sheprd),
# open or close a live Mockups tab; `just mockup help` says more.
# Draw UI ideas from one Luau file with the app's own components
mockup *args:
    #!/usr/bin/env bash
    set -euo pipefail
    cargo build --quiet --release -p moonframe-app --features capture
    bin="$(cd "${CARGO_TARGET_DIR:-target}" && pwd)/release/moonframe"
    # FILE and --out are read from where `just` was run, not from here.
    cd {{quote(invocation_directory())}}
    exec "$bin" mockup {{args}}

# Versions of the whole app side by side: new, check, draw, page (--open in
# Sheprd), open (a Variants tab), watch, try, apply; `just variants help`.
variants *args:
    #!/usr/bin/env bash
    set -euo pipefail
    cargo build --quiet --release -p moonframe-app --features capture
    bin="$(cd "${CARGO_TARGET_DIR:-target}" && pwd)/release/moonframe"
    # DIR and --into are read from where `just` was run, not from here.
    cd {{quote(invocation_directory())}}
    exec "$bin" variants {{args}}

# Cargo over the workspace without the apps in apps/, which
# `just product NAME test` checks.
framework := "python3 -B scripts/ci/framework.py"

# Format Rust (nightly rustfmt) and TOML (taplo).
format:
    cargo +{{nightly_toolchain}} fmt --all
    cargo +{{nightly_toolchain}} fmt --manifest-path crates/moonframe-media/engine/Cargo.toml
    taplo fmt

# Check Rust and TOML formatting without writing.
format-check:
    cargo +{{nightly_toolchain}} fmt --all -- --check
    cargo +{{nightly_toolchain}} fmt --manifest-path crates/moonframe-media/engine/Cargo.toml -- --check
    taplo fmt --check

# Fail when a source file (Rust, Python, shell, Swift, Luau) is over 1,000
# lines; split it by responsibility instead (AGENTS.md).
check-file-size:
    scripts/check-file-size.sh

# Build the Excalidraw plugin's page again from its pinned packages, after testing
# how it merges a mod's elements with the user's (needs Node).
excalidraw:
    cd examples/plugins/excalidraw/page && npm ci --ignore-scripts --no-audit --no-fund && npm test && npm run build

# Fail when a `keep-sorted start`/`end` region is out of order (AGENTS.md).
check-sorted:
    PYTHONDONTWRITEBYTECODE=1 python3 scripts/test_check_sorted.py
    python3 scripts/check-sorted.py

# Which runners CI's legs take: members' code on our own machines, everyone
# else's hosted (docs/self-hosted-runners.md).
test-ci-runners:
    PYTHONDONTWRITEBYTECODE=1 python3 -I scripts/test_ci_runners.py
    PYTHONDONTWRITEBYTECODE=1 python3 -I scripts/test_ci_sccache_wrap.py

# Fail when architectural or security invariants regress (GATED sync, temp files, URL parsing).
check-invariants:
    PYTHONDONTWRITEBYTECODE=1 python3 scripts/test_check_invariants.py
    python3 scripts/check-invariants.py

# Model-check every TLA+ spec in specs/tla/ with TLC (requires tla2tools.jar or `tlc`).
check-tla:
    scripts/check-tla.sh

# Sort every `keep-sorted start`/`end` region in place.
sort:
    python3 scripts/check-sorted.py --fix

# Verify Cargo.lock is in sync with workspace manifests.
lockfile-check:
    cargo fetch --locked

lint: lockfile-check
    {{framework}} clippy --all-targets --all-features -- -D warnings
    cargo clippy --locked -p moonframe-providers -p moonframe --no-default-features --features moonframe/alacritty --all-targets -- -D warnings
    cargo clippy --locked -p moonframe-app --no-default-features --features moonframe/sealed --all-targets -- -D warnings

test:
    {{framework}} test
    {{framework}} test --all-features
    cargo test --locked -p moonframe --no-default-features --features sealed --lib

# Play conformance/, the cases MoonSwift draws too (docs/moonswift-compat.md);
# `just conformance bless` fills each `expect` left null from what Moonframe draws.
conformance mode="":
    CONFORMANCE_BLESS={{ if mode == "bless" { "1" } else { "" } }} cargo test --locked -p moonframe-core --lib tests::conformance

# Audit the GitHub workflows (zizmor, actionlint) and the dependency graph
# (cargo-deny: advisories, licenses, sources) as CI does.
audit:
    zizmor .github/
    actionlint
    cargo deny check advisories bans licenses sources

# Build this Mac's apps with a [release] table, unsigned, as package.yml does.
package-apps out="target/dist":
    cargo build --locked --release -p moonframe-app
    scripts/release/package-apps.sh {{out}} target/release/moonframe

# Build this Mac's release packages, unsigned, as .github/workflows/package.yml
# does: the app and its disk image in target/dist.
package-macos out="target/dist":
    scripts/release/link-rust-llvm.sh
    cargo build --locked --release -p moonframe-app
    scripts/release/package-macos.sh {{out}} target/release/moonframe

# Release main's HEAD by hand, as every merge is on its own: for when that
# merge's Release run failed. See docs/releasing.md.
release:
    #!/usr/bin/env bash
    set -euo pipefail
    git fetch --quiet origin main
    sha=$(git rev-parse origin/main)
    test "$(git rev-parse HEAD)" = "$sha" || { echo "check out origin/main ($sha) first" >&2; exit 1; }
    test -z "$(git status --porcelain)" || { echo "the working tree is not clean" >&2; exit 1; }
    echo "Releasing $sha"
    gh workflow run release.yml --ref main -f expected_sha="$sha"
    gh workflow run release-apps.yml --ref main -f expected_sha="$sha"

ci: test-ci-plan format-check check-file-size check-sorted check-invariants test-ci-runners lint test test-t3 test-machines rune-check test-sealed-bundles component-types-check provider-types-check commonplace-plugin-check types providers providers-examples check-builtin components-check check-examples patterns-check wasm-guide-check

# Run a product, or a recipe of its own justfile.
[positional-arguments]
product name task="run" *args:
    python3 -B scripts/ci/product.py "$@"

# Build just one product, with its own features.
build-app name:
    python3 -B scripts/ci/product.py {{quote(name)}} build

# Exercise the Kotlin bridge against the native Luau VM.
kotlin-test:
    just _kotlin testDebugUnitTest

# Build the Android library in runtimes/moonkotlin/build/outputs/aar.
kotlin-build:
    just _kotlin assembleRelease

_kotlin task:
    #!/usr/bin/env bash
    set -euo pipefail
    cd runtimes/moonkotlin
    if [[ -z ${JAVA_HOME:-} ]] && command -v mise >/dev/null; then
        if jdk=$(mise where java@temurin-21 2>/dev/null); then export JAVA_HOME="$jdk"; fi
    fi
    if [[ -z ${ANDROID_HOME:-} && ! -f local.properties ]]; then
        for sdk in "${ANDROID_SDK_ROOT:-}" "$HOME/Library/Android/sdk" "$HOME/Android/Sdk" /opt/homebrew/share/android-commandlinetools; do
            if [[ -n $sdk && -d "$sdk/platforms" ]]; then export ANDROID_HOME="$sdk"; break; fi
        done
    fi
    exec ./gradlew --console=plain {{quote(task)}}

# Show jobs for explicit files, or all local changes since origin/main.
[positional-arguments]
ci-plan *args:
    python3 -B scripts/ci/plan.py "$@"

test-ci-plan:
    python3 -B -m unittest discover -s scripts/ci

# Run each product's checks independently.
check-apps:
    for app in apps/*/justfile; do just product "$(basename "$(dirname "$app")")" test || exit; done


# Compare CI selections with completed checks on recent pull requests.
ci-replay:
    python3 -B scripts/ci/replay.py

# Inspect the Explorer, record a scenario or verify one offline. No arguments prints the protocol.
[positional-arguments]
explorer *args:
    @cargo run --quiet --locked -p moonframe-docs --example explorer -- "$@"

# Preview, apply and undo a Luau change inside disposable workspaces.
live-edit:
    @cargo run --quiet --locked -p moonframe-docs --example live_edit

# Query, watch or explain semantic controls in the local example workspace.
[positional-arguments]
actions *args:
    @cargo run --quiet --locked -p moonframe-docs --example actions -- "$@"

# Inspect a conversation with a private JSON Lines connection on stdin/stdout.
[positional-arguments]
window-agent backend="gpui" *args:
    #!/usr/bin/env bash
    set -eu
    case "$1" in
        gpui) features=gpui,messaging ;;
        rune) features=rune ;;
        *) echo 'Expected gpui or rune' >&2; exit 2 ;;
    esac
    shift
    exec cargo run --quiet --locked -p moonframe-app --no-default-features --features "$features" --example window_agent -- --no-user "$@"

# Measure paired Luau declarations, or print one fixture with explicit or named.
[positional-arguments]
authoring *args:
    @cargo run --release --quiet --locked -p moonframe-docs --example authoring -- "$@"
