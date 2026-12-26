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
# Prints each call not given yet. A ring only says that there may be one: two
# readers of the bell, as an older connection's ends, take a byte each in turn,
# so the name one of them reads may be half of it.
given=' '
give() {
  for file in ask/*; do
    name="${file#ask/}"
    case "$name" in '' | *[!0-9-]*) continue ;; esac
    case "$given" in *" $name "*) continue ;; esac
    if [ -f "ask/$name" ] && [ ! -f "answer/$name" ]; then
      given="$given$name "
      printf 'call %s ' "$name"
      head -c 65537 "ask/$name"
    fi
  done
}
# Wakes the reader of an older connection, which then ends.
echo 0 >&3
printf '%s\n' "$mark"
{
  give
  while IFS= read -r ring <&3; do
    # A connection made since, as after a sleep, is the one to tell.
    if [ "$(cat line)" != $$ ]; then
      printf '%s\n' "$ring" >&3
      exit
    fi
    give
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
