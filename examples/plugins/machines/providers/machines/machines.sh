#!/usr/bin/env bash
# Prints Sheprd's virtual machines as one JSON line:
#   { "available", "reason"?, "slots"?, "machines": [ { "name", "state",
#     "cpus", "memory", "display", "disk", "reservation", "reserved" } ],
#     "busy"?, "error"? }
# every 30 seconds (every 3 while one is starting, every 300 without Sheprd), and at
# once on any message. A message `{ "start" | "claim" | "release" |
# "suspend": NAME }` runs that `sheprd machine` command on the machine NAME,
# one at a time; `busy` names it while it runs, and `error` says what the
# last one that failed said. Nothing here creates or deletes a machine.
# Exits when the app closes its stdin. SHEPRD_BIN points at another sheprd
# (tests).

POLL=30
FAST=3
# Without Sheprd, a look now and then in case it is installed.
RARE=300

bs='\'
dq='"'
# $1 as a JSON string in J.
jstr() {
    local s=$1
    s=${s//"$bs"/"$bs$bs"}
    s=${s//"$dq"/"$bs$dq"}
    s=$(printf '%s' "$s" | tr '\n\t\r' '   ' | tr -d '\000-\037')
    J="\"$s\""
}

# Where Sheprd puts its command: PATH first (an app opened from the Dock
# doesn't get the shell's PATH), then where it installs.
find_sheprd() {
    SHEPRD=
    if [ -n "$SHEPRD_BIN" ]; then
        [ -x "$SHEPRD_BIN" ] && SHEPRD=$SHEPRD_BIN
        return
    fi
    local dir
    local IFS=:
    for dir in $PATH:/usr/bin:/usr/local/bin:/opt/homebrew/bin:$HOME/.local/bin:/Applications/Sheprd.app/Contents/MacOS; do
        if [ -x "$dir/sheprd" ]; then
            SHEPRD=$dir/sheprd
            return
        fi
    done
}

# A number from text such as "4 CPUs" or "13.9 GB on disk"; null without one.
number() {
    local n
    n=$(printf '%s' "$1" | sed -n 's/^[^0-9]*\([0-9][0-9.]*\).*/\1/p')
    if [ -n "$n" ]; then N=$n; else N=null; fi
}

BUSY=
ERROR=
LAST=
STARTING=false
# The last list was not to be had, though Sheprd is there: ask again soon.
MISSED=false
# The slots and machines of the last list, as published.
KEPT=

# What is published of the machines kept, with the action running or why the
# last one failed, in the caller's `out`.
with_action() {
    out="{\"available\":true,$KEPT"
    if [ -n "$BUSY" ]; then
        jstr "$BUSY"
        out="$out,\"busy\":$J"
    fi
    if [ -n "$ERROR" ]; then
        jstr "$ERROR"
        out="$out,\"error\":$J"
    fi
    out="$out}"
}

publish() {
    find_sheprd
    local out
    if [ -z "$SHEPRD" ]; then
        out='{"available":false,"reason":"Sheprd is not installed here","machines":[]}'
    else
        local listing status
        listing=$("$SHEPRD" machine list 2>&1)
        status=$?
        # Exits 6 and 7: Sheprd is busy, or slow to answer. The machines are
        # still there, so what was said of them stands, screens and all; what
        # an action does or did is said as it is now.
        MISSED=false
        case $status in 6 | 7) MISSED=true ;; esac
        # Exit 4: no machines at all, which is not a problem.
        if [ "$MISSED" = true ] && [ -n "$KEPT" ]; then
            with_action
        elif [ "$status" -ne 0 ] && [ "$status" -ne 4 ]; then
            jstr "$(printf '%s\n' "$listing" | grep -v '^$' | tail -n 1)"
            out="{\"available\":false,\"reason\":$J,\"machines\":[]}"
            KEPT=
        else
            local slots=null machines= line name state cpus memory display disk reservation reserved
            STARTING=false
            while IFS= read -r line; do
                case $line in
                "VM slots:"*)
                    jstr "${line#VM slots: }"
                    slots=$J
                    continue
                    ;;
                *"	"*) ;;
                *) continue ;;
                esac
                IFS='	' read -r name state cpus memory display disk reservation <<EOF
$line
EOF
                [ -n "$name" ] || continue
                case $state in starting* | booting* | resuming*) STARTING=true ;; esac
                reserved=true
                case $reservation in "" | unreserved) reserved=false ;; esac
                local fields
                jstr "$name"
                fields="\"name\":$J"
                jstr "$state"
                fields="$fields,\"state\":$J"
                number "$cpus"
                fields="$fields,\"cpus\":$N"
                number "$memory"
                fields="$fields,\"memory\":$N"
                jstr "$display"
                fields="$fields,\"display\":$J"
                number "$disk"
                fields="$fields,\"disk\":$N"
                jstr "$reservation"
                fields="$fields,\"reservation\":$J,\"reserved\":$reserved"
                machines="$machines${machines:+,}{$fields}"
            done <<EOF
$listing
EOF
            KEPT="\"slots\":$slots,\"machines\":[$machines]"
            with_action
        fi
    fi
    [ "$out" = "$LAST" ] && return
    printf '%s\n' "$out"
    LAST=$out
}

# Runs `sheprd machine ACTION NAME` for a message naming one of the four
# actions and a plain machine name; anything else only refreshes.
act() {
    local line=$1 action name
    for action in start claim release suspend; do
        # A plain word starting with a letter or digit: never an option.
        name=$(printf '%s' "$line" | sed -n "s/.*\"message\":{\"$action\":\"\\([A-Za-z0-9][A-Za-z0-9._-]*\\)\"}.*/\\1/p")
        [ -n "$name" ] && break
    done
    [ -n "$name" ] || return
    [ -n "$SHEPRD" ] || return
    BUSY="$action $name"
    ERROR=
    publish
    local output
    if ! output=$("$SHEPRD" machine "$action" "$name" 2>&1 </dev/null); then
        ERROR=$(printf '%s\n' "$output" | grep -v '^$' | tail -n 1)
        [ -n "$ERROR" ] || ERROR="sheprd machine $action $name failed"
    fi
    printf 'sheprd machine %s %s: %s\n' "$action" "$name" "$output" >&2
    BUSY=
}

while true; do
    publish
    wait_for=$POLL
    if [ "$STARTING" = true ] || [ "$MISSED" = true ]; then wait_for=$FAST; fi
    [ -z "$SHEPRD" ] && wait_for=$RARE
    # bash 3.2 returns 1 for a timeout and for the end of input alike, so a
    # `read` that failed early means the app closed stdin.
    started=$SECONDS
    if IFS= read -r -t "$wait_for" line; then
        act "$line"
    elif [ "$?" -le 128 ] && [ $((SECONDS - started)) -lt $((wait_for - 1)) ]; then
        exit 0
    fi
done
