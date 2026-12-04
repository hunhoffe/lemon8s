#!/usr/bin/env bash
# Sourced by the end-to-end action's steps: the command that fails a step shows on the run's page, which anyone
# can read without signing in, unlike the log. Given a part's name, it also notes there how long the step took,
# since the API times a composite action only as a whole.

annotate_failure() {
  local status=$? command=$BASH_COMMAND
  command=$(sed -E 's/l8s[-_][0-9a-f]{16,}/<redacted>/g; s/([Bb]earer)[[:space:]]+[^[:space:]"]+/\1 <redacted>/g' <<< "$command")
  command=${command//%/%25}
  command=${command//$'\r'/%0D}
  command=${command//$'\n'/%0A}
  # On a line of its own, since the failed command's output may end without a newline.
  printf '\n::error title=End-to-end step failed::%s exited with %s\n' "${command:0:3000}" "$status"
}

set -E
trap annotate_failure ERR
if [ -n "${1:-}" ]; then
  annotated_part=$1
  trap 'echo "::notice title=timing::$annotated_part took $SECONDS s"' EXIT
fi
