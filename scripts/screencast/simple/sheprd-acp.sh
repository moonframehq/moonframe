#!/bin/sh
# Stands in for sheprd-acp in the guest: Simple's Mockup agent is the film's
# peer, run by the real program, here and on the made-up computer "Studio".
here=$(cd "$(dirname "$0")" && pwd -P)
film=$(cd "$here/../../../../film" && pwd)
case "$1" in
	mockup-serve) exit 0 ;;
	mockup) exec "$here/sheprd-acp-real" --headless --name Mockup -- /usr/bin/python3 "$film/peer.py" ;;
	# With its modes, as peer.py has them: Simple learns from past chats only
	# with an agent that has one that just reads.
	agents)
		echo '{ "agents": [{ "agent": "Mockup", "modes": { "current": "default", "available": [
			{ "id": "default", "name": "Ask First" }, { "id": "acceptEdits", "name": "Accept Edits" },
			{ "id": "plan", "name": "Plan" }] } }] }'
		exit 0 ;;
	# As Simple starts a chat on another computer: `--headless --cwd DIR ...`.
	--headless)
		case "$HOME" in
			*/film/studio) exec "$here/sheprd-acp-real" --headless --name Mockup --cwd "$3" -- /usr/bin/python3 "$film/peer.py" "$3" ;;
		esac ;;
esac
exec "$here/sheprd-acp-real" "$@"
