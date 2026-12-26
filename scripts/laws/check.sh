#!/usr/bin/env bash
# Check every law/proof directory (a directory holding LAWS.bend and PROOF.bend) with Bend 2.
# Usage: scripts/laws/check.sh [--bend /path/to/bend2/main.ts] [--verdict]
# Needs bun and Bend 2 (`bend` on PATH, or --bend with a checkout's bend2/main.ts); --verdict also needs
# Lean 4.34.0.
set -euo pipefail
usage() {
  echo "usage: scripts/laws/check.sh [--bend /path/to/bend2/main.ts] [--verdict]"
}
run=()
args=()
bend_set=0
bend_path=""
verdict_set=0
while [ "$#" -gt 0 ]; do
  case "$1" in
    -h|--help)
      usage
      exit 0
      ;;
    --bend)
      [ "$bend_set" -eq 0 ] || { echo "scripts/laws/check.sh: duplicate --bend argument" >&2; exit 2; }
      [ "$#" -ge 2 ] || { echo "scripts/laws/check.sh: --bend requires a path" >&2; exit 2; }
      bend_path=$2
      test -f "$bend_path" || { echo "scripts/laws/check.sh: --bend file not found: $bend_path" >&2; exit 2; }
      test -r "$bend_path" || { echo "scripts/laws/check.sh: --bend file not readable: $bend_path" >&2; exit 2; }
      case "$bend_path" in
        /*) ;;
        *) bend_path="$PWD/$bend_path" ;;
      esac
      bend_set=1
      shift 2
      ;;
    --verdict)
      [ "$verdict_set" -eq 0 ] || { echo "scripts/laws/check.sh: duplicate --verdict argument" >&2; exit 2; }
      args+=("$1")
      verdict_set=1
      shift
      ;;
    *)
      echo "scripts/laws/check.sh: unknown argument: $1" >&2
      usage >&2
      exit 2
      ;;
  esac
done
cd "$(dirname "${BASH_SOURCE[0]}")/../.."
if [ "$bend_set" -eq 1 ]; then
  command -v bun >/dev/null 2>&1 || { echo "scripts/laws/check.sh: bun not found on PATH (required for --bend)" >&2; exit 2; }
  run=(bun "$bend_path")
else
  command -v bend >/dev/null 2>&1 || { echo "scripts/laws/check.sh: Bend 2 not found: install bend or pass --bend" >&2; exit 2; }
  run=(bend)
fi
status=0
checked=0
start_secs=$SECONDS
dirs=()
while IFS= read -r -d '' laws; do
  [ -n "$laws" ] || continue
  dirs+=("$(dirname -- "$laws")")
done < <(git ls-files -z '*LAWS.bend')
[ "${#dirs[@]}" -gt 0 ] || { echo "scripts/laws/check.sh: no *LAWS.bend directories found" >&2; exit 1; }
while IFS= read -r -d '' dir; do
  [ -n "$dir" ] || continue
  if ! test -f "$dir/PROOF.bend"; then
    echo "scripts/laws/check.sh: missing $dir/PROOF.bend" >&2
    status=1
    continue
  fi
  checked=$((checked + 1))
  echo "== $dir"
  (cd -- "$dir" && "${run[@]}" PROOF.bend ${args[@]+"${args[@]}"}) || status=1
done < <(printf '%s\0' "${dirs[@]}" | sort -zu)
elapsed=$((SECONDS - start_secs))
echo "scripts/laws/check.sh: checked $checked law directories in ${elapsed}s"
exit "$status"
