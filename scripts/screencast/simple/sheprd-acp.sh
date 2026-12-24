#!/bin/sh
# Stands in for sheprd-acp in the guest: Simple's Mockup agent is the film's
# peer, run by the real program.
here=$(dirname "$0")
case "$1" in
	mockup-serve) exit 0 ;;
	mockup) exec "$here/sheprd-acp-real" --headless --name Mockup -- /usr/bin/python3 "$HOME/film/peer.py" ;;
esac
exec "$here/sheprd-acp-real" "$@"
