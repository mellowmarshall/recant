#!/usr/bin/env bash
# Check every law/proof directory (a directory holding LAWS.bend and PROOF.bend) with Bend 2.
# Usage: scripts/laws/check.sh [--bend /path/to/bend2/main.ts] [--verdict]
# Needs bun and Bend 2 (`bend` on PATH, or --bend with a checkout's bend2/main.ts); --verdict also needs
# Lean 4.34.0.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../.."
run=()
args=()
while [ "$#" -gt 0 ]; do
  case "$1" in
    --bend) run=(bun "$2"); shift 2 ;;
    *) args+=("$1"); shift ;;
  esac
done
if [ "${#run[@]}" -eq 0 ]; then
  command -v bend >/dev/null 2>&1 || { echo "scripts/laws/check.sh: Bend 2 not found: install bend or pass --bend" >&2; exit 2; }
  run=(bend)
fi
status=0
while IFS= read -r laws; do
  dir=$(dirname "$laws")
  echo "== $dir"
  (cd "$dir" && "${run[@]}" PROOF.bend "${args[@]}") || status=1
done < <(git ls-files '*LAWS.bend' | sort)
exit "$status"
