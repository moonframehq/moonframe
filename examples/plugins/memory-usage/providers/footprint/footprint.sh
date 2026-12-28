#!/usr/bin/env bash
# Prints the memory this app uses as one JSON line (types.luau):
#   { "available", "reason"?, "watching", "total", "app", "helpers", "helper_count",
#     "chats": [ { "cwd", "memory", "processes" } ] }
# in whole megabytes: every 30 seconds, and then only when the total moved by
# 2% or a chat came or went; every 2 once a mod says "watch", until "rest".
# `watching` says which, so that one window whose sheet is open can ask again
# after another said "rest".
# Exits when the app closes its stdin.
#
# A chat's program leaves the app's process tree when the app quits (it goes
# on, and the next launch attaches to it), so chats are found by the process
# ids the `chat` provider saves. An id may since be another program's: only
# one started as a chat (`--headless --cwd DIR`) counts.

WATCH=2
REST=30

APP=$PPID
SAVED=${XDG_STATE_HOME:-$HOME/.local/state}/moonframe/chat/${MOONFRAME_PROFILE:-default}.json

# Prints "TOTAL CHATS JSON".
look() {
    local ids watching
    ids=$(grep -o '"pid":[0-9][0-9]*' "$SAVED" 2>/dev/null | tr -dc '0-9\n' | tr '\n' ' ')
    [ "$every" = "$WATCH" ] && watching=true || watching=false
    LC_ALL=C ps -axwwo pid=,ppid=,rss=,args= 2>/dev/null | LC_ALL=C awk -v app="$APP" -v self="$$" -v ids="$ids" -v watching="$watching" '
        function mb(kb) { return int(kb / 1024 + 0.5) }
        # By hand: awks differ on backslashes in what `gsub` puts in.
        function quoted(text,    out, i, letter) {
            gsub(/[\001-\037]/, " ", text)
            for (i = 1; i <= length(text); i++) {
                letter = substr(text, i, 1)
                out = out (letter == "\\" || letter == "\"" ? "\\" : "") letter
            }
            return "\"" out "\""
        }
        BEGIN {
            count = split(ids, list, " ")
            for (i = 1; i <= count; i++) saved[list[i]] = 1
        }
        {
            pid = $1
            parent[pid] = $2
            rss[pid] = $3
            if (!(pid in saved)) next
            at = index($0, " --headless --cwd ")
            if (!at) next
            folder = substr($0, at + 18)
            # What the `chat` provider always gives after the folder, whose
            # name may hold a ` --` of its own.
            if (match(folder, / --(choose|load|mcp-server) /)) folder = substr(folder, 1, RSTART - 1)
            cwd[pid] = folder
            order[++chats] = pid
        }
        END {
            if (!(app in rss)) exit
            for (pid in rss) {
                # The nearest above it that has a line of its own.
                at = pid
                for (steps = 0; steps < 64 && (at in rss); steps++) {
                    if (at == self) break
                    if ((at in cwd) || at == app) {
                        memory[at] += rss[pid]
                        processes[at]++
                        break
                    }
                    at = parent[at]
                }
            }
            own = mb(rss[app])
            helpers = mb(memory[app] - rss[app])
            total = own + helpers
            for (i = 1; i <= chats; i++) {
                pid = order[i]
                total += mb(memory[pid])
                out = out (i > 1 ? "," : "") sprintf("{\"cwd\":%s,\"memory\":%d,\"processes\":%d}", quoted(cwd[pid]), mb(memory[pid]), processes[pid])
            }
            printf "%d %d {\"available\":true,\"watching\":%s,\"total\":%d,\"app\":%d,\"helpers\":%d,\"helper_count\":%d,\"chats\":[%s]}\n", total, chats, watching, total, own, helpers, processes[app] - 1, out
        }'
}

every=$REST
last=
last_total=0
last_every=
last_chats=0
publish() {
    local total chats json moved
    read -r total chats json <<EOF
$(look)
EOF
    if [ -z "$json" ]; then
        total=0 chats=0
        json='{"available":false,"reason":"The running programs cannot be listed here","chats":[]}'
    fi
    [ "$json" = "$last" ] && return
    if [ "$every" = "$REST" ] && [ "$every" = "$last_every" ] && [ "$last_total" -gt 0 ] && [ "$chats" = "$last_chats" ]; then
        moved=$((total - last_total))
        [ $((${moved#-} * 50)) -lt "$last_total" ] && return
    fi
    printf '%s\n' "$json"
    last=$json last_every=$every last_total=$total last_chats=$chats
}

while true; do
    publish
    # bash 3.2 returns 1 for a timeout and for the end of input alike, so a
    # `read` that failed early means the app closed stdin.
    started=$SECONDS
    if IFS= read -r -t "$every" line; then
        case $line in
        *'"message":"watch"}') every=$WATCH ;;
        *'"message":"rest"}') every=$REST ;;
        esac
    elif [ "$?" -le 128 ] && [ $((SECONDS - started)) -lt $((every - 1)) ]; then
        exit 0
    fi
done
