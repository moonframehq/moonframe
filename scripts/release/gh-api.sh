#!/usr/bin/env bash
# `gh api`, trying again when GitHub fails to answer: one 502 used to fail
# main's whole run after every check had passed. For reads only, as a request
# that failed may still have been carried out. Prints an answer only once it
# is whole, so a page that fails halfway leaves nothing behind.
set -euo pipefail

errors=$(mktemp)
trap 'rm -f "$errors"' EXIT
for pause in 5 15 45 0; do
  if answer=$(gh api "$@" 2>"$errors"); then
    [[ -z $answer ]] || printf '%s\n' "$answer"
    exit 0
  fi
  cat "$errors" >&2
  # GitHub answered, and would again: not found, not allowed, not valid.
  ! grep -qE 'HTTP (400|401|404|422)' "$errors" || exit 1
  (( pause == 0 )) || sleep "$pause"
done
exit 1
