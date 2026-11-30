#!/usr/bin/env bash
# Print one CHANGELOG.md release section (heading dropped), minus any
# "### Developers" subsection. Used for the echophrase-releases GitHub Release
# notes. Run from repo root.
#   bash scripts/changelog-section.sh          # newest released section
#   bash scripts/changelog-section.sh v1.0.1   # a specific version
set -euo pipefail
WANT="${1:-}"
awk -v want="$WANT" '
  /^## \[/ {
    if ($0 ~ /Unreleased/) { on=0; next }
    if (done) exit
    on = (want == "") ? 1 : index($0, "## [" want "]") == 1
    if (on) done=1
    next
  }
  !on { next }
  /^<!-- discord:/ { next }
  /^### Developers/ { dev=1; next }
  /^#{1,3} / { dev=0 }
  !dev { print }
' CHANGELOG.md | sed '/./,$!d'
