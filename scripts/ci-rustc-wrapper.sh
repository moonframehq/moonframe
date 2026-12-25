#!/usr/bin/env bash
# The compiler, through a self-hosted runner's compile cache while that works
# (docs/self-hosted-runners.md). Cargo runs this as RUSTC_WRAPPER, set by
# scripts/ci-clean-self-hosted.sh; CI_COMPILE_CACHE is the runner's own.
#
# sccache fails a compiler call when it can't start, as while the shared cache
# is out of reach, which can come and go within a job. The cache only saves
# time, so the call is then made without it, as are all later ones of the job.
set -uo pipefail

off=${RUNNER_TEMP:-}/compile-cache-off
if [[ -z ${CI_COMPILE_CACHE:-} || -z ${RUNNER_TEMP:-} || -e $off ]]; then
  exec "$@"
fi

# Cargo names a package's programs to its tests in variables such as
# CARGO_BIN_EXE_moonframe-schedulerd. No shell variable has a `-`, and the
# runner's own is a script for sh, which on Ubuntu drops those it can't name.
line=$'\n'
if [[ $line$(env) =~ ${line}CARGO_BIN_EXE_[^=]*- ]]; then
  exec "$@"
fi

# sccache holds a compiler's messages back until it is done, so this may too.
said=$(mktemp "$RUNNER_TEMP/compile-XXXXXX") || exec "$@"
"$CI_COMPILE_CACHE" "$@" 2>"$said"
code=$?
problem=
case $code in
  0) ;;
  # It is missing or can't run, which no compiler answers with.
  126 | 127) problem="$CI_COMPILE_CACHE can't run (exit $code)" ;;
  *) problem=$(grep -m 1 '^sccache: error' "$said") ;;
esac
if [[ -z $problem ]]; then
  cat "$said" >&2
  rm -f "$said"
  exit "$code"
fi
rm -f "$said"
# The first call to see it says so on the run's page.
if (set -o noclobber; : >"$off") 2>/dev/null && [[ -n ${GITHUB_STEP_SUMMARY:-} ]]; then
  echo "${RUNNER_NAME:-This runner} can't use its compile cache, so this job builds without it: \`$problem\`" >>"$GITHUB_STEP_SUMMARY"
fi
exec "$@"
