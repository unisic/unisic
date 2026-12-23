#!/usr/bin/env bash
# The text of a GitHub release: the English names from CHANGELOG.md and a link to the
# full changelog. Usage: scripts/gen-changelog.sh <version>   # markdown to stdout
set -euo pipefail

version="${1:?usage: gen-changelog.sh <version>}"
repo="${GITHUB_REPOSITORY:-unisic/unisic}"
notes="$(awk -v v="## $version" '
  /^## /  { in_version = $0 == v; in_english = 0; next }
  /^### / { in_english = in_version && $0 == "### English"; next }
  in_english { gsub(/^\*\*|\*\*$/, "### "); sub(/ *### $/, ""); print }
' "$(dirname "$0")/../CHANGELOG.md")"
if [[ -z "$notes" ]]; then
  echo "CHANGELOG.md has no English notes for $version" >&2
  exit 1
fi
printf '%s\n\n' "$notes"
echo "**Full changelog:** https://unisic.app/changelog/"
# SignPath Foundation asks every download page to link the policy.
echo
echo "[Code signing policy](https://github.com/${repo}#code-signing-policy) · [Privacy policy](https://github.com/${repo}/blob/HEAD/PRIVACY.md)"
