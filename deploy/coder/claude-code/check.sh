#!/bin/sh
set -eu
answer=$(claude -p "Reply with exactly one word: pong")
echo "$answer"
[ "$(printf '%s' "$answer" | tr '[:upper:]' '[:lower:]' | tr -cd '[:lower:]')" = pong ]
