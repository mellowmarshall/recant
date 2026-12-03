#!/usr/bin/env python3
"""recant's env-read command (contracts.fleet.reads, devtools#980): every env name recant's code,
scripts and units read, as the one JSON object the host's fleet check judges:

    {"NAME": ["tracked file", ...], ...}

It reads the tracked files of the checkout (tests and fixtures excepted: they fabricate names). Code
files by their language's read shapes, shell scripts and
systemd units by env_reads_shell. Each of these was the host playbook's scan (devtools' copy of it); now it is recant's own,
and the host only judges the answer (PLAYBOOK §1.2). Exit 0, or non-zero with the reason on stderr.
"""

from __future__ import annotations

import json
import os
import re
import subprocess
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import env_reads_shell  # noqa: E402

# Each code language recant holds: its env read shapes.
READ_SHAPES = {k: re.compile(v) for k, v in {
    '.c': '\\b(?:std::)?(?:g_)?getenv\\(\\s*"([A-Z_][A-Z0-9_]*)\\"',
    '.h': '\\b(?:std::)?(?:g_)?getenv\\(\\s*"([A-Z_][A-Z0-9_]*)\\"',
    '.py': 'os\\.environ\\[\\s*["\']([A-Z_][A-Z0-9_]*)["\']|os\\.environ\\.get\\(\\s*["\']([A-Z_][A-Z0-9_]*)["\']|os\\.getenv\\(\\s*["\']([A-Z_][A-Z0-9_]*)["\']',
    '.rs': 'env::var(?:_os)?\\(\\s*"([A-Z_][A-Z0-9_]*)\\"',
}.items()}
SOURCE = re.compile(r"\.(" + "|".join(e.lstrip(".") for e in READ_SHAPES) + r"|sh|bash|hosts|service|timer|socket|target)$")
SKIP_SUFFIX = (".json", ".md", ".txt", ".html", ".lock", ".png", ".jpg")


def tracked(root: str) -> list[str]:
    out = subprocess.run(["git", "-C", root, "-c", "core.quotePath=false", "ls-files", "-z"],
                         capture_output=True, check=True).stdout.decode("utf-8", "replace")
    return [p for p in out.split("\0") if p and os.path.isfile(os.path.join(root, p))]


def texts_of(root: str, files: list[str]) -> dict[str, str]:
    """The files that may read an env name: source files, and an extensionless script by its shebang."""
    texts: dict[str, str] = {}
    for rel in files:
        if env_reads_shell._EXEMPT.search(rel):
            continue
        try:
            with open(os.path.join(root, rel), encoding="utf-8", errors="replace") as f:
                if SOURCE.search(rel):
                    texts[rel] = f.read()
                elif "." not in os.path.basename(rel) and not rel.endswith(SKIP_SUFFIX):
                    first = f.readline()
                    if re.match(r"^#!\s*/.*\b(bash|sh)\b", first):
                        texts[rel] = first + f.read()
        except OSError:
            continue
    return texts


def reads(root: str) -> dict[str, list[str]]:
    texts = texts_of(root, tracked(root))
    found: dict[str, set[str]] = {}
    for rel, text in texts.items():
        if env_reads_shell.is_shell(rel, text) or env_reads_shell.is_systemd(rel):
            continue
        shape = READ_SHAPES.get(os.path.splitext(rel)[1])
        names = {next(g for g in m.groups() if g) for m in shape.finditer(text)} if shape else set()
        names.discard("PATH")
        for name in names:
            found.setdefault(name, set()).add(rel)
    for name, files in env_reads_shell.reads(root, list(texts), texts).items():
        found.setdefault(name, set()).update(files)
    return {n: sorted(f) for n, f in sorted(found.items())}


if __name__ == "__main__":
    json.dump(reads(os.getcwd()), sys.stdout, indent=1)
    sys.stdout.write("\n")
