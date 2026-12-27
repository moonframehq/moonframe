#!/usr/bin/env bash
# Real taps on the Simple prototype in a simulator, against a window this Mac
# runs. Each round has a server of its own, as the window keeps its state.
#   scripts/simple-phone-test.sh "iPhone 17 Pro" [ROUNDS]
set -euo pipefail
cd "$(dirname "$0")/.."

device="${1:?name a simulator, or give its id}"
rounds="${2:-1}"
port=7373
if [[ "$device" =~ ^[0-9A-F-]{36}$ ]]; then where="id=$device"; else where="platform=iOS Simulator,name=$device"; fi

root=$(cd ../.. && pwd)
cargo build --locked --quiet --manifest-path "$root/Cargo.toml" -p simple-host --example serve
serve="${CARGO_TARGET_DIR:-$root/target}/debug/examples/serve"
if nc -z 127.0.0.1 "$port"; then
    echo "port $port is taken: stop what listens there" >&2
    exit 1
fi

phone=(xcodebuild -project MoonSwift.xcodeproj -scheme SimplePhone -configuration Debug
    -destination "$where" -derivedDataPath build/DerivedData CODE_SIGNING_ALLOWED=NO -quiet)
"${phone[@]}" build-for-testing

server=""
trap '[[ -z "$server" ]] || kill "$server" 2>/dev/null || true' EXIT
for round in $(seq "$rounds"); do
    "$serve" "$port" < /dev/null > "build/simple-phone-$round.log" 2>&1 &
    server=$!
    rm -rf "build/simple-phone-$round.xcresult"
    "${phone[@]}" -resultBundlePath "build/simple-phone-$round.xcresult" test-without-building
    kill "$server"
    wait "$server" 2>/dev/null || true
    server=""
    echo "round $round passed"
done
