#!/usr/bin/env bash
# recant's shell lint (the shellcheck step in playbook.json; copied from devtools): every tracked .sh and .bash
# file, and every extensionless one with a shell shebang, with the repo's .shellcheckrc.
#
# One shellcheck per file, several at once, the largest files first so the longest ones do not start
# last (devtools#536): one process for all 153 files took 30 s of a 44 s playbook check. At most one per
# core (nproc, as the ship queue counts them) and at most 8, since the largest files each hold up to
# 150 MB and CI hosts run other repos' CI beside this. Each file's findings go to a file of their own
# and are printed whole at the end, so parallel output never mixes. Python lists the files: a bash read
# per tracked file took another second.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../.."
cores=$(nproc 2>/dev/null || getconf _NPROCESSORS_ONLN 2>/dev/null || echo 4)
jobs=$((cores < 8 ? cores : 8))
out=$(mktemp -d)
trap 'rm -rf "$out"' EXIT
status=0
git ls-files -z | python3 -c '
import os, re, sys
SHEBANG = re.compile(rb"^#!\S*(/|\s)(env\s+)?(ba|da|k)?sh\b")
files = []
for path in sys.stdin.buffer.read().split(b"\0"):
    base = os.path.basename(path)
    if base.endswith((b".sh", b".bash")):
        files.append(path)
    elif path and b"." not in base and os.path.isfile(path):
        with open(path, "rb") as fh:
            if SHEBANG.match(fh.readline()):
                files.append(path)
files.sort(key=lambda p: os.path.getsize(p) if os.path.isfile(p) else 0, reverse=True)
sys.stdout.buffer.write(b"".join(p + b"\0" for p in files))
' | xargs -0 -n 1 -P "$jobs" sh -c 'shellcheck -- "$1" > "$(mktemp "$0/out.XXXXXX")" 2>&1' "$out" || status=$?
cat "$out"/out.* 2>/dev/null || true
exit "$status"
