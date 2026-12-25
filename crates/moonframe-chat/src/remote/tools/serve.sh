#!/bin/sh
# The MCP server an agent on another computer is given for the tools of the
# user's own (see tools.rs). It runs beside that agent and does nothing itself:
# a call becomes a file in `ask`, which the app reads over its own login there,
# and the app's answer a file in `answer`. It listens nowhere.
umask 077
LC_ALL=C
export LC_ALL
cd "${0%/*}" || exit 1
mkdir -p ask answer
# The other end may make it at the same moment.
mkfifo bell 2>/dev/null
[ -p bell ] || exit 1
own=$$
count=0
rmdir "lock-$own" 2>/dev/null

# The `id` and `method` of a request, as its JSON has them, a tab between.
scan='{
  n = length($0); depth = 0; want = 0; key = ""
  for (i = 1; i <= n; i++) {
    c = substr($0, i, 1)
    if (c == "\"") {
      from = i
      for (i++; i <= n; i++) {
        d = substr($0, i, 1)
        if (d == "\\") i++
        else if (d == "\"") break
      }
      text = substr($0, from, i - from + 1)
      if (depth == 1 && want) value[key] = text
      else if (depth == 1) key = text
    } else if (c == "{" || c == "[") depth++
    else if (c == "}" || c == "]") depth--
    else if (depth == 1 && c == ":") want = 1
    else if (depth == 1 && c == ",") want = 0
    else if (depth == 1 && want && c ~ /[-0-9.]/) value[key] = value[key] c
  }
  printf "%s\t%s\n", value["\"id\""], value["\"method\""]
}'

# Prints its input as one answer: calls end in any order, and never mix.
say() {
  until mkdir "lock-$own" 2>/dev/null; do sleep 0.1; done
  cat
  rmdir "lock-$own"
}

result() {
  printf '{"jsonrpc":"2.0","id":%s,"result":%s}\n' "$1" "$2" | say
}

refuse() {
  result "$1" "{\"content\":[{\"type\":\"text\",\"text\":\"$2\"}],\"isError\":true}"
}

# Whether the person turned the tools off: over the last connection, or as the
# chat ended.
is_off() {
  [ ! -f off ] || return 0
  { IFS= read -r last <line; } 2>/dev/null || return 1
  [ -f "off-$last" ]
}

# Waits for the answer to call $1, whose request has the id $2.
await() {
  waited=0
  while [ ! -f "answer/$1" ]; do
    # The server ended meanwhile.
    [ -f "ask/$1" ] || return
    if is_off; then
      refuse "$2" 'The person turned these tools off.'
      break
    fi
    # In 0.3 s: the app says at once that it heard, and has the person's answer
    # within ten minutes.
    if [ $waited -ge 2200 ] || { [ $waited -ge 50 ] && [ ! -f "answer/$1.heard" ]; }; then
      refuse "$2" 'Their computer is not connected now. Go on without it, or ask them.'
      break
    fi
    waited=$((waited + 1))
    sleep 0.3
  done
  [ ! -f "answer/$1" ] || say <"answer/$1"
  rm -f "ask/$1" "answer/$1" "answer/$1.heard"
}

while IFS= read -r line; do
  [ ${#line} -le 65536 ] || continue
  found="$(printf '%s\n' "$line" | awk "$scan")"
  id="${found%%	*}"
  method="${found#*	}"
  [ -n "$id" ] || continue
  case "$method" in
    '"initialize"')
      result "$id" '{"protocolVersion":"2025-06-18","capabilities":{"tools":{}},"serverInfo":{"name":"their-computer","version":"1"}}'
      ;;
    '"ping"') result "$id" '{}' ;;
    '"tools/list"') result "$id" "{\"tools\":$(cat tools.json)}" ;;
    '"tools/call"')
      count=$((count + 1))
      name="$own-$count"
      rm -f "answer/$name" "answer/$name.heard"
      printf '%s\n' "$line" >"ask/.$name" && mv "ask/.$name" "ask/$name"
      await "$name" "$id" </dev/null &
      # Opened both ways, it waits for nobody to read.
      printf '%s\n' "$name" 1<>bell
      ;;
    *) printf '{"jsonrpc":"2.0","id":%s,"error":{"code":-32601,"message":"no such method"}}\n' "$id" | say ;;
  esac
done
rm -f "ask/$own-"* "answer/$own-"*
