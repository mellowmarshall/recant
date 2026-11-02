#!/usr/bin/env python3
"""recant's dead-code check (copied from devtools) for Python, shell, JavaScript and C (the deadcode step in playbook.json, devtools#557).

A function, method or class is dead when no code, test, config, HTML page or cgo call names it. Each definition
site is judged on its own: it is alive when its own file names it beyond its definitions, or when a file that does
not define that name names it. So of two `helper`s called once, only the caller's own copy lives, and a `main`
every script defines is judged per script. A comment, a docstring, a C prototype or a Markdown page runs nothing,
so it is no use. Every other tracked text file is (YAML, JSON, HTML, Go's `C.name`, a CLI table), even where the
name is only a word there. Shell has one function namespace, where a later definition (a test's stub) replaces an
earlier one, so a shell name is judged as a whole: alive while any file names it beyond its definitions. A name a framework calls by convention, which no file of ours names, is listed with its
reason in scripts/lint/deadcode.ignore. Not seen: a call through a computed name. Go has its own step (go.sh
deadcode).
"""

from __future__ import annotations

import ast
import fnmatch
import os
import re
import subprocess
import sys
from collections import Counter, defaultdict

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
IGNORE = os.path.join(ROOT, "scripts", "lint", "deadcode.ignore")
SHEBANG = re.compile(rb"^#!\S*(/|\s)(env\s+)?(ba|da|k)?sh\b")
TOKEN = re.compile(r"[A-Za-z_$][\w$]*")
KEYWORDS = {"if", "for", "while", "switch", "return", "sizeof", "else", "do", "catch", "function", "with",
            "constructor"}

# One pattern per language: group 1 is the name a line defines. C is read by c_heads (a head can span lines).
DEFS = {
    "python": [re.compile(r"^\s*(?:async\s+)?def\s+(\w+)\s*[(\[]"), re.compile(r"^\s*class\s+(\w+)\b")],
    "shell": [re.compile(r"^\s*(?:function\s+)?([A-Za-z_][\w:.-]*)\s*\(\)\s*(?:\{|\(|$)"),
              re.compile(r"^\s*function\s+([A-Za-z_][\w:.-]*)\s*(?:\{|$)")],
    "js": [re.compile(r"^\s*(?:export\s+)?(?:async\s+)?function\s*\*?\s*([A-Za-z_$][\w$]*)\s*\("),
           re.compile(r"^\s*(?:export\s+)?(?:const|let|var)\s+([A-Za-z_$][\w$]*)\s*=\s*(?:async\s+)?"
                      r"(?:function\b|\([^)]*\)\s*=>|[A-Za-z_$][\w$]*\s*=>)"),
           re.compile(r"^\s*(?:export\s+)?class\s+([A-Za-z_$][\w$]*)"),
           # A class or object method: indented `name(args) {`, its body on that line or below. Its arguments hold
           # no parenthesis, so a call that passes a callback (`it("x", function () {`) is no definition.
           re.compile(r"^\s+(?:(?:static|async|get|set)\s+)*\*?([A-Za-z_$][\w$]*)\s*\([^()]*\)\s*\{")],
}
# A C function head starts at column 0: `type name(`, its parameters possibly on the next lines.
C_HEAD = re.compile(r"^(?:[A-Za-z_][\w\s*]*?[\s*])?([A-Za-z_]\w*)\s*\(")
COMMENT_LINE = {"python": re.compile(r"^\s*#"), "shell": re.compile(r"^\s*#"),
                "js": re.compile(r"^\s*(//|/\*|\*)"), "c": re.compile(r"^\s*(//|/\*|\*)")}
# unittest runs these by name: a TestCase subclass and its test and fixture methods.
TEST_CLASS = re.compile(r"^\s*class\s+\w+\s*\([^)]*TestCase[^)]*\)")
TEST_METHOD = re.compile(r"^(test\w*|setUp\w*|tearDown\w*|asyncSetUp|asyncTearDown)$")


def tracked() -> list[str]:
    out = subprocess.run(["git", "-C", ROOT, "ls-files", "-z"], capture_output=True, check=True).stdout
    return [p for p in out.decode().split("\0") if p and os.path.isfile(os.path.join(ROOT, p))]


def language(rel: str, head: bytes) -> str | None:
    ext = os.path.splitext(rel)[1]
    if ext == ".py":
        return "python"
    if ext in (".sh", ".bash") or (ext == "" and SHEBANG.match(head)):
        return "shell"
    if ext in (".js", ".jsx", ".mjs", ".cjs"):
        return "js"
    if ext in (".c", ".h"):
        return "c"
    return None


def ignored() -> list[tuple[str, str]]:
    """(path glob, name glob) pairs: each line of the ignore file is `PATH NAME  # why`."""
    pairs = []
    with open(IGNORE, encoding="utf-8") as fh:
        for line in fh:
            words = line.split("#", 1)[0].split()
            if len(words) == 2:
                pairs.append((words[0], words[1]))
            elif words:
                sys.exit(f"deadcode.ignore: want `PATH NAME  # why`, got {line.strip()!r}")
    return pairs


def docstring_lines(text: str) -> set[int]:
    try:
        tree = ast.parse(text)
    except (SyntaxError, ValueError):
        return set()
    out: set[int] = set()
    for node in ast.walk(tree):
        if isinstance(node, (ast.Module, ast.ClassDef, ast.FunctionDef, ast.AsyncFunctionDef)) and node.body:
            first = node.body[0]
            if isinstance(first, ast.Expr) and isinstance(first.value, ast.Constant) \
                    and isinstance(first.value.value, str):
                out.update(range(first.lineno, (first.end_lineno or first.lineno) + 1))
    return out


def c_heads(lines: list[str]) -> list[tuple[int, int, str, bool]]:
    """(first line, last line, name, is a definition) for each C function head; a head that ends in `;` is a
    prototype. The parameters may span lines: they are read to the closing parenthesis."""
    out = []
    for i, line in enumerate(lines):
        m = C_HEAD.match(line)
        if not m or m.group(1) in KEYWORDS or m.group(1).isupper():  # all caps: a macro use, G_DEFINE_TYPE (...)
            continue
        depth, j, rest = 0, i, ""
        while j < len(lines) and j < i + 30:
            seg = lines[j] if j > i else line[m.start(1):]
            for k, ch in enumerate(seg):
                depth += (ch == "(") - (ch == ")")
                if depth == 0 and ch == ")":
                    rest = seg[k + 1:]
                    break
            if rest or depth == 0:
                break
            j += 1
        rest = rest.strip()
        if depth == 0 and rest.endswith(";"):
            out.append((i + 1, j + 1, m.group(1), False))
        elif depth == 0 and (rest == "" or rest.startswith("{")):  # the body below, or on this line
            out.append((i + 1, j + 1, m.group(1), True))
    return out


def code_of(lang: str | None, text: str) -> str:
    """TEXT without what runs nothing: whole-line comments, Python docstrings and C prototypes."""
    if lang is None:
        return text
    lines = text.splitlines()
    drop = docstring_lines(text) if lang == "python" else set()
    if lang == "c":
        for first, last, _, is_def in c_heads(lines):
            if not is_def:
                drop.update(range(first, last + 1))
    return "\n".join(line for n, line in enumerate(lines, 1) if n not in drop and not COMMENT_LINE[lang].match(line))


def definitions(lang: str, text: str) -> list[tuple[int, str]]:
    lines = text.splitlines()
    if lang == "c":
        return [(first, name) for first, _, name, is_def in c_heads(lines) if is_def]
    found = []
    for n, line in enumerate(lines, 1):
        if lang == "python" and TEST_CLASS.match(line):
            continue
        for pat in DEFS[lang]:
            m = pat.match(line)
            if not m:
                continue
            name = m.group(1)
            if name not in KEYWORDS and not (lang == "python" and (
                    name.startswith("__") and name.endswith("__") or TEST_METHOD.match(name))):
                found.append((n, name))
            break
    return found


def main() -> int:
    skip = ignored()
    uses: dict[str, Counter[str]] = {}
    texts: dict[str, str] = {}
    defs: list[tuple[str, int, str, str]] = []
    unreadable = []
    for rel in tracked():
        try:
            with open(os.path.join(ROOT, rel), "rb") as fh:
                raw = fh.read()
        except OSError as err:
            unreadable.append(f"{rel}: {err.strerror}")
            continue
        if b"\0" in raw[:8192]:
            continue
        text = raw.decode("utf-8", "replace")
        lang = language(rel, raw[:128])
        if lang:
            defs.extend((rel, n, name, lang) for n, name in definitions(lang, text))
        # The ignore file names what it excuses: a name there is no use of it, or one entry would excuse that
        # name in every file, whatever its path.
        if not rel.endswith(".md") and os.path.join(ROOT, rel) != IGNORE:
            texts[rel] = code_of(lang, text)
            uses[rel] = Counter(TOKEN.findall(texts[rel]))
    if unreadable:
        print("deadcode: cannot judge the tree; these tracked files cannot be read:\n  " + "\n  ".join(unreadable))
        return 1
    defined_in: dict[str, Counter[str]] = defaultdict(Counter)
    for rel, _, name, _ in defs:
        defined_in[name][rel] += 1
    # A shell name with `-`, `:` or `.` is no single token: count it as a word in each file.
    for name in (n for n in defined_in if not TOKEN.fullmatch(n)):
        pat = re.compile(rf"(?<![\w.:-]){re.escape(name)}(?![\w:-])")
        for rel, text in texts.items():
            uses[rel][name] = len(pat.findall(text))
    total = Counter()
    for counts in uses.values():
        total.update(counts)
    dead = []
    for rel, n, name, lang in defs:
        here = uses.get(rel, Counter())[name] > defined_in[name][rel]
        if lang == "shell":
            elsewhere = total[name] > sum(defined_in[name].values())
        else:
            elsewhere = total[name] - sum(uses.get(f, Counter())[name] for f in defined_in[name]) > 0
        if not here and not elsewhere \
                and not any(fnmatch.fnmatch(rel, p) and fnmatch.fnmatchcase(name, g) for p, g in skip):
            dead.append((rel, n, name))
    for rel, n, name in sorted(dead):
        print(f"{rel}:{n}: {name} is defined and named nowhere else")
    if dead:
        print(f"deadcode: {len(dead)} unused definition(s). Delete each, or, when a framework calls it by "
              "convention, list it in scripts/lint/deadcode.ignore with the reason.")
    return 1 if dead else 0


if __name__ == "__main__":
    sys.exit(main())
