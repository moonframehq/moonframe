# The app's end of serve.sh, run over its login: prints each call as
# `call <name> <request>`, and takes `heard <name>`, `answer <name> <response>`
# and `off`. $base and $mark are set before this.
umask 077
cd "$base/tools" 2>/dev/null || exit 1
mkdir -p ask answer
# The other end may make it at the same moment.
mkfifo bell 2>/dev/null
[ -p bell ] || exit 1
rm -f off off-*
echo $$ >line
exec 3<>bell
give() {
  case "$1" in '' | *[!0-9-]*) return ;; esac
  if [ -f "ask/$1" ] && [ ! -f "answer/$1" ]; then
    printf 'call %s ' "$1"
    head -c 65537 "ask/$1"
  fi
}
# Wakes the reader of an older connection, which then ends.
echo 0 >&3
printf '%s\n' "$mark"
{
  for file in ask/*; do give "${file#ask/}"; done
  while IFS= read -r name <&3; do
    # A connection made since, as after a sleep, is the one to tell.
    if [ "$(cat line)" != $$ ]; then
      printf '%s\n' "$name" >&3
      exit
    fi
    give "$name"
  done
} &
reader=$!
trap 'kill "$reader" 2>/dev/null' EXIT
trap 'exit 1' HUP INT PIPE TERM
while IFS=' ' read -r word name rest; do
  if [ "$word" = off ]; then
    # Its own alone: turned on again meanwhile, a newer connection is not off.
    : >"off-$$"
    exit 0
  fi
  case "$name" in '' | *[!0-9-]*) continue ;; esac
  [ -f "ask/$name" ] || continue
  case "$word" in
    heard) : >"answer/$name.heard" ;;
    answer) printf '%s\n' "$rest" >"answer/.$name" && mv "answer/.$name" "answer/$name" ;;
  esac
done
