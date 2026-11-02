#!/usr/bin/env python3
"""recant's line count: the command playbook.json declares as contracts.size.command.

Prints {"<file>": <code lines>} for every tracked source file.
  py     a line counts when a token other than a comment, newline or string-only
         statement (docstring) sits on it.
  shell  non-blank lines that are not `#` comments.
"""

from __future__ import annotations

import io
import json
import subprocess
import sys
import tokenize

SKIP = {tokenize.COMMENT, tokenize.NL, tokenize.NEWLINE, tokenize.INDENT, tokenize.DEDENT, tokenize.ENDMARKER}


def python_lines(text: str) -> int:
    lines: set[int] = set()
    prev = tokenize.NEWLINE
    for tok in tokenize.generate_tokens(io.StringIO(text).readline):
        is_docstring = tok.type == tokenize.STRING and prev in (tokenize.NEWLINE, tokenize.INDENT, tokenize.DEDENT)
        if tok.type not in SKIP and not is_docstring:
            lines.update(range(tok.start[0], tok.end[0] + 1))
        if tok.type not in (tokenize.NL, tokenize.COMMENT):
            prev = tok.type
    return len(lines)


def shell_lines(text: str) -> int:
    return sum(1 for line in text.splitlines() if line.strip() and not line.lstrip().startswith("#"))


COUNTERS = {".py": python_lines, ".sh": shell_lines, ".bash": shell_lines}


def main() -> int:
    files = subprocess.run(["git", "ls-files", "-z"], check=True, capture_output=True).stdout.split(b"\0")
    out = {}
    for raw in files:
        path = raw.decode()
        counter = next((fn for ext, fn in COUNTERS.items() if path.endswith(ext)), None)
        if counter:
            with open(path, encoding="utf-8") as fh:
                out[path] = counter(fh.read())
    json.dump(out, sys.stdout, indent=1, sort_keys=True)
    print()
    return 0


if __name__ == "__main__":
    sys.exit(main())
