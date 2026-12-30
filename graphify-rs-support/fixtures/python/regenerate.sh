#!/usr/bin/env bash
# Regenerate all fixture graphs (or verify them with --check) using the shared script.
set -euo pipefail
HERE=$(cd "$(dirname "$0")" && pwd)
exec "$HERE/../regenerate.sh" "$@"
