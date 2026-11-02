#!/usr/bin/env python3
"""recant's line count: the command playbook.json declares as contracts.size.command.

Prints {"<file>": <code lines>} for every tracked source file.
  py     a line counts when a token other than a comment, newline or string-only
         statement (docstring) sits on it.
  shell  non-blank lines that are not `#` comments.
  rust   non-blank lines outside `//` line comments and `/* */` block comments.
"""

from __future__ import annotations

import io
import json
import re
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


def rust_lines(text: str) -> int:
    """Rust code lines: string, raw-string and char literals are code, so `//` or `/*` inside them is not a comment."""
    count, depth, i, n = 0, 0, 0, len(text)
    line_has_code = False
    in_str, raw_hashes = False, -1  # raw_hashes >= 0 while inside r#"..."#
    while i < n:
        c = text[i]
        if c == "\n":
            count += line_has_code
            line_has_code = False
            i += 1
            continue
        if in_str:
            line_has_code = True
            if raw_hashes >= 0:
                end = '"' + "#" * raw_hashes
                if text.startswith(end, i):
                    in_str, raw_hashes, i = False, -1, i + len(end)
                    continue
            elif c == "\\":
                i += 2
                continue
            elif c == '"':
                in_str = False
            i += 1
            continue
        if depth:
            if text.startswith("/*", i):
                depth, i = depth + 1, i + 2
            elif text.startswith("*/", i):
                depth, i = depth - 1, i + 2
            else:
                i += 1
            continue
        if text.startswith("//", i):
            while i < n and text[i] != "\n":
                i += 1
            continue
        if text.startswith("/*", i):
            depth, i = 1, i + 2
            continue
        raw = re.match(r'b?r(#*)"', text[i:]) if c in "rb" and (i == 0 or not (text[i - 1].isalnum() or text[i - 1] == "_")) else None
        if raw:
            in_str, raw_hashes, line_has_code, i = True, len(raw.group(1)), True, i + raw.end()
            continue
        if c == '"':
            in_str, line_has_code, i = True, True, i + 1
            continue
        char = re.match(r"'(\\.[^']*|[^'\\])'", text[i:]) if c == "'" else None
        if char:
            line_has_code, i = True, i + char.end()
            continue
        if not c.isspace():
            line_has_code = True
        i += 1
    return count + line_has_code


COUNTERS = {".py": python_lines, ".sh": shell_lines, ".bash": shell_lines, ".rs": rust_lines}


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
