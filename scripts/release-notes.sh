#!/usr/bin/env bash
# Print a starting point for the release notes of VERSION: its
# "## Update — date — VERSION" section of docs/roadmap.md, plus a link to the
# full notes. The release is created as a draft, so these get edited before
# publishing.
#
#   scripts/release-notes.sh X.Y.Z
set -euo pipefail

cd "$(dirname "$0")/.."
version="${1:?usage: release-notes.sh X.Y.Z}"

section=$(awk -v v="$version" '
    /^## / { if (inside) exit; if ($0 ~ ("— " v "$")) { inside = 1; next } }
    inside { print }
' docs/roadmap.md)

if [ -z "$(printf '%s' "$section" | tr -d '[:space:]')" ]; then
    echo "release-notes: no roadmap section for $version" >&2
    exit 1
fi

printf '%s\n\nFull notes: [`docs/roadmap.md`](docs/roadmap.md).\n' "$section"
