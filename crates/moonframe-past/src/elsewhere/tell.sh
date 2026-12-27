# Runs on another of the user's computers and prints what was said in their
# chats with agents there. It only reads. Headers start their line; all that is
# a chat's comes after a tab, so nothing in one can pass for a header.
LC_ALL=C
export LC_ALL
days=365
if stat -c %Y / >/dev/null 2>&1; then when='stat -c %Y=%n'; else when='stat -f %m=%N'; fi

# The files of one agent: its name, their folder, how deep they are, their name,
# the lines that matter, those that do not, and the longest that may.
files() {
  [ -d "$2" ] || return 0
  (cd "$2" && find . -mindepth "$3" -maxdepth "$3" -type f -name "$4" -mtime "-$days" -exec $when {} + 2>/dev/null) |
    sort -rn | while IFS='=' read -r at path; do
      path="${path#./}"
      [ -r "$2/$path" ] || continue
      printf 'file %s %s %s\n' "$1" "$at" "$path"
      grep -E -- "$5" "$2/$path" | grep -vE -- "$6" | awk -v most="$7" 'length($0) <= most { print "\t" $0 }'
    done
}

# Rows of a SQLite database, each a JSON value on a line.
rows() {
  if [ "$reader" = sqlite3 ]; then
    sqlite3 -readonly "$1" "$2" 2>/dev/null
  else
    python3 -I -c 'import sqlite3, sys, urllib.parse
at = "file:" + urllib.parse.quote(sys.argv[1]) + "?mode=ro"
for row in sqlite3.connect(at, uri=True).execute(sys.argv[2]):
    sys.stdout.buffer.write(row[0].encode("utf-8", "replace") + b"\n")' "$1" "$2" 2>/dev/null
  fi | awk '{ print "\t" $0 }'
}

opencode() {
  [ -f "$1" ] || return 0
  reader=
  for one in sqlite3 python3; do
    if [ -z "$reader" ] && command -v "$one" >/dev/null 2>&1; then
      # An old one may not read JSON.
      if [ "$one" = python3 ]; then
        python3 -I -c 'import sqlite3; sqlite3.connect(":memory:").execute("select json_object()")' >/dev/null 2>&1 && reader=python3
      else
        sqlite3 :memory: 'select json_object()' >/dev/null 2>&1 && reader=sqlite3
      fi
    fi
  done
  if [ -z "$reader" ]; then
    printf 'unread opencode\n'
    return 0
  fi
  since="(cast(strftime('%s', 'now') as integer) - $days * 86400) * 1000"
  chats="'at', time_updated, 'cwd', directory, 'title', title, 'hidden', parent_id is not null or time_archived is not null"
  said="'text', substr(text, 1, 65536)"
  printf 'rows opencode 2\n'
  rows "$1" "select json_object('chat', id, $chats) from session_v2 where time_updated > $since"
  rows "$1" "select json_object('in', session_id, 'user', user, $said) from (
      select m.session_id, m.seq, 1 as user, 0 as kept, 0 as at, json_extract(m.data, '\$.text') as text
        from session_message m where m.type = 'user'
      union all
      select m.session_id, m.seq, 0, 0, c.key, json_extract(c.value, '\$.text')
        from session_message m, json_each(m.data, '\$.content') c
        where m.type = 'assistant' and json_extract(c.value, '\$.type') = 'text'
      union all
      select m.session_id, m.seq, 0, 1, p.ordinal, json_extract(p.data, '\$.text')
        from session_part p join session_message m on m.id = p.message_id
        where m.type = 'assistant' and p.type = 'text')
    where text is not null and session_id in (select id from session_v2
      where parent_id is null and time_archived is null and time_updated > $since)
    order by session_id, seq, kept, at"
  printf 'rows opencode 1\n'
  rows "$1" "select json_object('chat', id, $chats) from session where time_updated > $since"
  rows "$1" "select json_object('in', session_id, 'user', user, $said) from (
      select m.session_id, m.time_created as at, m.id as message, p.id as part,
          json_extract(m.data, '\$.role') = 'user' as user, json_extract(p.data, '\$.text') as text
        from message m join part p on p.message_id = m.id
        where json_extract(m.data, '\$.role') in ('user', 'assistant')
          and json_extract(p.data, '\$.type') = 'text' and json_extract(p.data, '\$.synthetic') is not 1)
    where text is not null and session_id in (select id from session
      where parent_id is null and time_archived is null and time_updated > $since)
    order by session_id, at, message, part"
}

tell() {
  printf 'home %s\n' "$HOME"
  files claude "${CLAUDE_CONFIG_DIR:-$HOME/.claude}/projects" 2 '*.jsonl' \
    '"type": ?"(user|assistant)"|"aiTitle"' '"type": ?"(tool_result|tool_use|thinking)"' 65536
  files codex "${CODEX_HOME:-$HOME/.codex}/sessions" 4 'rollout-*.jsonl' \
    '"type": ?"(session_meta|message)"' '"role": ?"(developer|system)"' 262144
  files copilot "${COPILOT_HOME:-$HOME/.copilot}/session-state" 2 'events.jsonl' \
    '"type": ?"(session\.start|user\.message|assistant\.message)"' '^$' 65536
  files gemini "$HOME/.gemini/tmp" 2 '.project_root' '' '^$' 4096
  files gemini "$HOME/.gemini/tmp" 3 'session-*.json*' '' '^$' 1048576
  files pi "${PI_CODING_AGENT_DIR:-$HOME/.pi/agent}/sessions" 2 '*.jsonl' \
    '"type": ?"(session|message|session_info)"' '"role": ?"toolResult"' 65536
  opencode "${XDG_DATA_HOME:-$HOME/.local/share}/opencode/opencode.db"
  printf 'end\n'
}

tell | gzip -c
