"""Per-crate meter-budget module parsing and target diffing for `ci_select` (#2668).

Parses `crates/recant-meter-budgets/src/<crate>.rs` at merge-base and `HEAD` so
edits to individual test budget entries preserve target-level narrowing on the
owning crate (e.g. `cli_selfhost`), while failing closed to all crate targets on
scaffold changes, block comments, raw strings, unknown/deleted test names, or
cross-crate inclusions.
"""

from __future__ import annotations

import posixpath
import re
from typing import Callable

from ci_select_graph import target_of_rs

_BUDGET_ARRAY_RE = re.compile(
    r"pub\s*\(\s*super\s*\)\s+const\s+ENTRIES\s*:\s*&\s*\[\s*Entry\s*\]\s*=\s*&\s*\["
)
_BUDGET_NAME_RE = re.compile(r'^\(\s*"([A-Za-z_][A-Za-z0-9_]*)"\s*,')


def is_per_crate_budget_path(path: str) -> bool:
    """True for `crates/recant-meter-budgets/src/<crate>.rs` (excluding `lib.rs`)."""
    return (
        posixpath.dirname(path) == "crates/recant-meter-budgets/src"
        and path.endswith(".rs")
        and posixpath.basename(path) != "lib.rs"
    )


def _strip_rust_line_comments(text: str) -> str | None:
    """Strip `//` comments outside string literals; fail closed on multi-line/raw strings, char literals, or block comments."""
    out: list[str] = []
    for raw in text.splitlines():
        in_str = False
        escaped = False
        cut = len(raw)
        i = 0
        while i < len(raw):
            ch = raw[i]
            if escaped:
                escaped = False
                i += 1
                continue
            if in_str:
                if ch == "\\":
                    escaped = True
                elif ch == '"':
                    in_str = False
                i += 1
                continue
            if ch == "'" or (ch == "r" and i + 1 < len(raw) and raw[i + 1] in ('"', "#")):
                return None
            if ch == '"':
                in_str = True
                i += 1
                continue
            if ch == "/" and i + 1 < len(raw):
                nxt = raw[i + 1]
                if nxt == "/":
                    cut = i
                    break
                if nxt == "*":
                    return None
            i += 1
        if in_str or escaped:
            return None
        out.append(raw[:cut])
    return "\n".join(out)


def _parse_budget_entries(text: str) -> tuple[str, dict[str, str]] | None:
    """Parse a per-crate budget module into `(normalized_scaffold, {test_name: normalized_entry})`."""
    stripped = _strip_rust_line_comments(text)
    if stripped is None:
        return None
    m = _BUDGET_ARRAY_RE.search(stripped)
    if not m:
        return None
    pos = m.end()
    depth = 1
    in_str = False
    escaped = False
    end_idx = -1
    while pos < len(stripped):
        ch = stripped[pos]
        if escaped:
            escaped = False
        elif in_str:
            if ch == "\\":
                escaped = True
            elif ch == '"':
                in_str = False
        elif ch == '"':
            in_str = True
        elif ch == "[":
            depth += 1
        elif ch == "]":
            depth -= 1
            if depth == 0:
                end_idx = pos
                break
        pos += 1
    if end_idx < 0:
        return None

    scaffold = " ".join((stripped[: m.end()] + stripped[end_idx:]).split())
    body = stripped[m.end() : end_idx]

    entries: dict[str, str] = {}
    i = 0
    n = len(body)
    while i < n:
        while i < n and body[i] in " \t\r\n,":
            i += 1
        if i >= n:
            break
        if body[i] != "(":
            return None
        start = i
        p_depth = 0
        b_depth = 0
        in_str = False
        escaped = False
        while i < n:
            ch = body[i]
            if escaped:
                escaped = False
            elif in_str:
                if ch == "\\":
                    escaped = True
                elif ch == '"':
                    in_str = False
            elif ch == '"':
                in_str = True
            elif ch == "(":
                p_depth += 1
            elif ch == ")":
                p_depth -= 1
                if p_depth == 0 and b_depth == 0:
                    i += 1
                    break
            elif ch == "[":
                b_depth += 1
            elif ch == "]":
                b_depth -= 1
            i += 1
        if p_depth != 0 or b_depth != 0:
            return None
        item = " ".join(body[start:i].split())
        nm = _BUDGET_NAME_RE.match(item)
        if not nm:
            return None
        name = nm.group(1)
        if name in entries:
            return None
        entries[name] = item
    return scaffold, entries


def diff_budget_targets(
    old_text: str,
    new_text: str,
    crate_dir: str,
    pkg_name: str,
    rs_sources: dict[str, str],
    opt_in_targets: set[str] | None = None,
    inclusion_readers: dict[str, set[str]] | None = None,
) -> set[str] | None:
    """Return exact Cargo targets under `crate_dir` whose budget entries changed, or None to fail closed."""
    old_parsed = _parse_budget_entries(old_text)
    new_parsed = _parse_budget_entries(new_text)
    if old_parsed is None or new_parsed is None:
        return None
    old_scaffold, old_entries = old_parsed
    new_scaffold, new_entries = new_parsed
    if old_scaffold != new_scaffold:
        return None
    changed_names = {
        k for k in set(old_entries) | set(new_entries) if old_entries.get(k) != new_entries.get(k)
    }
    if not changed_names:
        return set()

    prefix = crate_dir + "/"
    crate_files = [(p, txt) for p, txt in rs_sources.items() if p.startswith(prefix)]
    affected: set[str] = set()
    matched_paths: list[str] = []
    for name in sorted(changed_names):
        pat = re.compile(rf"\bfn\s+{re.escape(name)}\s*[<(]")
        found_any = False
        for path, txt in crate_files:
            code = "\n".join(l for l in txt.splitlines() if not l.lstrip().startswith("//"))
            if pat.search(code):
                found_any = True
                tgt = target_of_rs(path, crate_dir, pkg_name, rs_sources, opt_in_targets)
                if tgt is None:
                    return None
                affected.add(tgt)
                matched_paths.append(path)
        if not found_any:
            return None

    if inclusion_readers and matched_paths:
        visited: set[str] = set(matched_paths)
        queue: list[str] = [r for p in matched_paths for r in inclusion_readers.get(p, ())]
        while queue:
            reader = queue.pop()
            if reader in visited:
                continue
            visited.add(reader)
            queue.extend(inclusion_readers.get(reader, ()))
            if not reader.startswith(prefix):
                return None
            r_tgt = target_of_rs(reader, crate_dir, pkg_name, rs_sources, opt_in_targets)
            if r_tgt is None:
                return None
            affected.add(r_tgt)
    return affected


def read_merge_base_budget_blobs(
    root: str,
    base: str,
    changed: list[str],
    git_fn: Callable[[str, list[str]], bytes],
    read_tree_fn: Callable[[str, str, list[str], bool], dict[str, str]],
) -> dict[str, str] | None:
    """Read changed per-crate budget modules from `merge-base(base, HEAD)`, or None to fail closed."""
    budget_paths = [p for p in changed if is_per_crate_budget_path(p)]
    if not budget_paths:
        return None
    try:
        mb = git_fn(root, ["merge-base", base, "HEAD"]).decode("utf-8", errors="replace").strip()
        if not mb:
            return None
        return read_tree_fn(root, mb, budget_paths, False)
    except RuntimeError:
        return None
