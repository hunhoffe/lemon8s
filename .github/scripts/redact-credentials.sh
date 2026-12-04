#!/usr/bin/env bash
# Rancher Desktop logs the Docker config it writes, with the runner's Docker Hub credential in it. This
# replaces each credential's value, in JSON, escaped JSON, or JavaScript's printed objects, with <redacted>:
# in place in each file named, or from stdin to stdout.
set -euo pipefail

redact='s/((auth|identitytoken|registrytoken|password)\\?["'\'']?[[:space:]]*:[[:space:]]*\\?["'\''])[^"'\''\\]*/\1<redacted>/g'
if [ $# -gt 0 ]; then
  sed -E -i "$redact" "$@"
else
  sed -E "$redact"
fi
