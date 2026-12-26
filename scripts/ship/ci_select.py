#!/usr/bin/env python3
"""Adaptive CI suite selector for recant (PLAYBOOK §15, #750).

Reads committed changes from `git diff --name-only --no-renames -z <base>...HEAD`
(defaulting `<base>` to `$PLAYBOOK_BASE` or `origin/main`), builds the workspace
crate reverse-dependency graph and tier inventory directly from tracked files at
`HEAD`, and prints exactly one JSON line on stdout:

    {"suites": ["tier1-0", "tier1-1", ...], "full": bool, "reason": "..."}
"""

from __future__ import annotations

import argparse
import json
import os
import posixpath
import re
import subprocess
import sys

TIERS = ("tier1", "tier2", "tier3")
ALL_SUITES = tuple(f"{tier}-{shard}" for tier in TIERS for shard in range(2))
FULL_PATHS = frozenset(
    (
        "Cargo.toml",
        "Cargo.lock",
        "rust-toolchain.toml",
        ".cargo/config.toml",
    )
)
PLAYBOOK_ONLY_FILES = frozenset(
    (
        "playbook.json",
        "fleet-shape.json",
        ".tree-guard.conf",
        ".gitignore",
        ".shellcheckrc",
    )
)
PLAYBOOK_ONLY_PREFIXES = (
    "editors/",
    "config/contracts/",
    "scripts/lint/",
    "scripts/generate/",
    "scripts/laws/",
    "scripts/baseline/",
    "scripts/host-deps/",
    "scripts/layout/",
    "scripts/spice/",
)
SPEC_SEEDS: dict[str, tuple[str, ...]] = {
    "spec/core/": ("crates/recant-ast", "crates/recant-syntax", "crates/recant-mir", "crates/recant-smt"),
    "spec/lang/": ("crates/recant-syntax",),
    "spec/isa/": (
        "crates/recant-emu",
        "crates/recant-lawgen",
        "crates/recant-smt",
        "crates/recant-backend",
    ),
    "spec/mir/": ("crates/recant-mir",),
    "spec/engine/": ("crates/recant-engine", "crates/recant-cli", "crates/recant-viz"),
    "spec/apps/": ("crates/recant-cli",),
}
SELFHOST_SEEDS: tuple[str, ...] = ("crates/recant-cli",)
TIER3_SOLVER_SEEDS: tuple[str, ...] = (
    "crates/recant-smt",
    "crates/recant-cli",
    "crates/recant-core-model",
)
HEADER_RE = re.compile(r"^\s*\[{1,2}\s*(.+?)\s*\]{1,2}\s*$")
PATH_RE = re.compile(r'\bpath\s*=\s*"([^"]+)"')
PKG_NAME_RE = re.compile(r'^\s*name\s*=\s*"([^"]+)"')
WORKSPACE_DEP_RE = re.compile(r"\bworkspace\s*=\s*true\b")
TIER2_MARKER = '#[ignore = "tier2"]'
TIER3_PREFIX = '#[ignore = "needs Z3'


def _package_name(manifest_text: str, fallback: str) -> str:
    in_pkg = False
    for raw in manifest_text.splitlines():
        line = _strip_comment(raw).strip()
        if not line:
            continue
        m = HEADER_RE.match(line)
        if m:
            in_pkg = _header_segments(m.group(1)) == ["package"]
            continue
        if in_pkg:
            nm = PKG_NAME_RE.match(line)
            if nm:
                return nm.group(1)
    return posixpath.basename(fallback)


def _strip_comment(line: str) -> str:
    in_str = False
    quote = ""
    escaped = False
    for i, ch in enumerate(line):
        if escaped:
            escaped = False
            continue
        if in_str:
            if ch == "\\" and quote == '"':
                escaped = True
            elif ch == quote:
                in_str = False
        elif ch in ('"', "'"):
            in_str = True
            quote = ch
        elif ch == "#":
            return line[:i]
    return line


def _header_segments(header: str) -> list[str]:
    segs: list[str] = []
    cur: list[str] = []
    in_str = False
    quote = ""
    for ch in header:
        if in_str:
            if ch == quote:
                in_str = False
            else:
                cur.append(ch)
        elif ch in ('"', "'"):
            in_str = True
            quote = ch
        elif ch == ".":
            segs.append("".join(cur).strip())
            cur = []
        else:
            cur.append(ch)
    segs.append("".join(cur).strip())
    return segs


def _is_dep_section(header: str) -> bool:
    segs = _header_segments(header)
    return any(
        s in ("dependencies", "dev-dependencies", "build-dependencies") for s in segs
    )


def _longest_manifest(path: str, manifest_dirs: set[str]) -> str | None:
    cur = posixpath.dirname(path)
    while cur:
        if cur in manifest_dirs:
            return cur
        parent = posixpath.dirname(cur)
        if parent == cur:
            break
        cur = parent
    return None


def build_graph(
    manifests: dict[str, str],
    rs_sources: dict[str, str],
) -> tuple[dict[str, set[str]], dict[str, set[str]], dict[str, set[str]], bool]:
    """Build (normal_rev_deps, dev_rev_deps, direct_suites, has_workspace_dep)."""
    manifest_dirs = set(manifests)
    normal_rev_deps: dict[str, set[str]] = {d: set() for d in manifest_dirs}
    dev_rev_deps: dict[str, set[str]] = {d: set() for d in manifest_dirs}
    direct_suites: dict[str, set[str]] = {d: {"tier1"} for d in manifest_dirs}
    has_workspace_dep = False

    # Link any nested manifest directory (e.g. crates/recant-baseline/firmware)
    # to its enclosing parent manifest so edits trigger the parent closure.
    for d in manifest_dirs:
        parent = _longest_manifest(d, manifest_dirs - {d})
        if parent is not None:
            normal_rev_deps[d].add(parent)

    for d, text in manifests.items():
        in_dep = False
        is_dev = False
        for raw in text.splitlines():
            line = _strip_comment(raw).strip()
            if not line:
                continue
            m = HEADER_RE.match(line)
            if m:
                in_dep = _is_dep_section(m.group(1))
                is_dev = "dev-dependencies" in _header_segments(m.group(1))
                continue
            if not in_dep:
                continue
            if WORKSPACE_DEP_RE.search(line):
                has_workspace_dep = True
            for rel in PATH_RE.findall(line):
                target = posixpath.normpath(posixpath.join(d, rel))
                if target in manifest_dirs and target != d:
                    graph = dev_rev_deps if is_dev else normal_rev_deps
                    graph[target].add(d)

    for path, text in rs_sources.items():
        owner = _longest_manifest(path, manifest_dirs)
        if owner is None:
            continue
        suites = direct_suites[owner]
        if TIER2_MARKER in text:
            suites.add("tier2")
        if TIER3_PREFIX in text:
            suites.add("tier3")

    return normal_rev_deps, dev_rev_deps, direct_suites, has_workspace_dep


def _closure_dirs(
    seeds: list[str],
    normal_rev_deps: dict[str, set[str]],
    dev_rev_deps: dict[str, set[str]],
) -> set[str]:
    seen: set[str] = set()
    stack = [s for s in seeds if s in normal_rev_deps]
    while stack:
        cur = stack.pop()
        if cur in seen:
            continue
        seen.add(cur)
        stack.extend(normal_rev_deps[cur] - seen)
    return seen | {dependent for d in seen for dependent in dev_rev_deps[d]}


def _closure_suites(
    seeds: list[str],
    normal_rev_deps: dict[str, set[str]],
    dev_rev_deps: dict[str, set[str]],
    direct_suites: dict[str, set[str]],
) -> tuple[set[str], set[str]]:
    seen = _closure_dirs(seeds, normal_rev_deps, dev_rev_deps)
    out: set[str] = set()
    for d in seen:
        out.update(direct_suites[d])
    return out, seen


def _ordered(suites: set[str]) -> list[str]:
    return [f"{t}-{k}" for t in TIERS if t in suites for k in range(2)]


def select_paths(
    changed: list[str],
    manifests: dict[str, str],
    rs_sources: dict[str, str],
) -> dict[str, object]:
    """Compute the selection dict for CHANGED paths against the HEAD crate graph."""
    if not changed:
        return {"suites": [], "full": False, "packages": [], "reason": "no changes"}

    # PLAYBOOK §15 (`pb_ci.py:113`) requires a diff of only `*.md` files to
    # select no test suites; `ci.always` (`playbook`) still guards
    # `spec/lang/README.md`, `spec/lang/DIAGNOSTICS.md`, and included crate
    # README doctests via `playbook.json` contracts.
    if all(p.endswith(".md") for p in changed):
        return {"suites": [], "full": False, "packages": [], "reason": "docs only"}

    full_hits = sorted(p for p in changed if p in FULL_PATHS)
    if full_hits:
        return {
            "suites": list(ALL_SUITES),
            "full": True,
            "packages": None,
            "reason": f"root pin: {', '.join(full_hits)}",
        }

    normal_rev_deps, dev_rev_deps, direct_suites, has_workspace_dep = build_graph(manifests, rs_sources)
    manifest_dirs = set(manifests)
    pkg_names = {d: _package_name(txt, d) for d, txt in manifests.items()}
    suites: set[str] = set()
    selected_dirs: set[str] | None = set()
    reasons: list[str] = []

    def add_reason(label: str) -> None:
        if label not in reasons:
            reasons.append(label)

    def select_all(label: str) -> None:
        nonlocal selected_dirs
        suites.update(TIERS)
        selected_dirs = None
        add_reason(label)

    def select_closure(seeds: list[str], label: str) -> None:
        s_suites, s_dirs = _closure_suites(seeds, normal_rev_deps, dev_rev_deps, direct_suites)
        suites.update(s_suites)
        if selected_dirs is not None:
            selected_dirs.update(s_dirs)
        add_reason(label)

    def select_seeds_or_all(seeds: tuple[str, ...], label: str) -> None:
        if all(s in manifest_dirs for s in seeds):
            select_closure(list(seeds), label)
        else:
            select_all(label)

    for p in sorted(set(changed)):
        if p in PLAYBOOK_ONLY_FILES or p.startswith(PLAYBOOK_ONLY_PREFIXES):
            continue
        if p.startswith("scripts/fleet/"):
            suites.add("tier1")
            if selected_dirs is not None and "crates/recant-cli" in manifest_dirs:
                selected_dirs.add("crates/recant-cli")
            add_reason("scripts/fleet")
        elif p.startswith("scripts/ship/"):
            if p.endswith(".md"):
                continue
            if p == "scripts/ship/tier3-solver.sh":
                select_seeds_or_all(TIER3_SOLVER_SEEDS, p)
            else:
                select_all("scripts/ship")
        elif p.startswith("scripts/smt/"):
            select_closure(["crates/recant-smt"], "scripts/smt")
        elif p in ("energy.lock", "config/energy.budgets"):
            select_closure(["crates/recant-cli"], p)
        elif p in ("SKILL.md", "llms.txt"):
            select_seeds_or_all(("crates/recant-cli",), p)
        elif p == "certs.lock":
            select_closure(["crates/recant-smt"], p)
        elif p == "config/tools-dir":
            select_closure(
                [
                    "crates/recant-spice",
                    "crates/recant-baseline",
                    "crates/recant-smt",
                ],
                p,
            )
        elif (
            spec_prefix := next((sp for sp in SPEC_SEEDS if p.startswith(sp)), None)
        ) is not None:
            select_seeds_or_all(SPEC_SEEDS[spec_prefix], spec_prefix.rstrip("/"))
        elif p.startswith("selfhost/"):
            select_seeds_or_all(SELFHOST_SEEDS, "selfhost")
        elif p.startswith("crates/"):
            if has_workspace_dep:
                select_all("workspace-dep-fallback")
                continue
            owner = _longest_manifest(p, manifest_dirs)
            if owner is None:
                select_all("unowned-crate-path")
                continue
            # Per-crate budget module under recant-meter-budgets only affects
            # its owning crate (plus recant-cli's Tier 1 budget check).
            if (
                owner == "crates/recant-meter-budgets"
                and p.startswith("crates/recant-meter-budgets/src/")
                and p.endswith(".rs")
                and posixpath.basename(p) != "lib.rs"
            ):
                stem = posixpath.basename(p).removesuffix(".rs").replace("_", "-")
                target_dir = f"crates/recant-{stem}"
                if target_dir in manifest_dirs:
                    # Only the owning crate's own tests + recant-cli Tier 1 budgets check.
                    suites.update(direct_suites[target_dir])
                    suites.add("tier1")
                    if selected_dirs is not None:
                        selected_dirs.add(owner)
                        selected_dirs.add(target_dir)
                    add_reason(f"recant-meter-budgets/{stem}")
                    continue
            select_closure([owner], owner.removeprefix("crates/"))
        elif p.endswith(".md"):
            continue
        else:
            select_all(f"unmapped:{p}")

    ordered = _ordered(suites)
    if not ordered:
        reason = "docs/playbook only"
        packages: list[str] | None = []
    else:
        shown = reasons[:4]
        suffix = f" (+{len(reasons) - 4} more)" if len(reasons) > 4 else ""
        reason = ", ".join(shown) + suffix
        packages = (
            None
            if selected_dirs is None
            else sorted({pkg_names[d] for d in selected_dirs if d in pkg_names})
        )
    return {"suites": ordered, "full": False, "packages": packages, "reason": reason}


def _git(root: str, args: list[str], stdin: bytes | None = None) -> bytes:
    proc = subprocess.run(
        ["git", "-C", root, *args],
        input=stdin,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
    )
    if proc.returncode != 0:
        err = proc.stderr.decode("utf-8", errors="replace").strip()
        raise RuntimeError(f"git {' '.join(args)} failed: {err}")
    return proc.stdout


def _read_head_files(root: str, paths: list[str]) -> dict[str, str]:
    if not paths:
        return {}
    req = "".join(f"HEAD:{p}\n" for p in paths).encode("utf-8")
    raw = _git(root, ["cat-file", "--batch"], stdin=req)
    out: dict[str, str] = {}
    pos = 0
    for p in paths:
        nl = raw.index(b"\n", pos)
        header = raw[pos:nl].decode("utf-8", errors="replace")
        pos = nl + 1
        parts = header.split()
        if len(parts) < 3 or parts[1] == "missing":
            raise RuntimeError(f"git cat-file missing HEAD:{p}")
        size = int(parts[2])
        body = raw[pos : pos + size]
        pos += size + 1  # trailing newline after object body
        out[p] = body.decode("utf-8", errors="replace")
    return out


def select_from_repo(root: str, base: str) -> dict[str, object]:
    diff_raw = _git(root, ["diff", "--name-only", "--no-renames", "-z", f"{base}...HEAD"])
    changed = [
        x.decode("utf-8", errors="replace") for x in diff_raw.split(b"\0") if x
    ]
    tree_raw = _git(root, ["ls-tree", "-r", "-z", "--name-only", "HEAD", "crates"])
    tracked = [
        x.decode("utf-8", errors="replace") for x in tree_raw.split(b"\0") if x
    ]
    manifest_paths = [p for p in tracked if posixpath.basename(p) == "Cargo.toml"]
    rs_paths = [p for p in tracked if p.endswith(".rs")]
    blobs = _read_head_files(root, manifest_paths + rs_paths)
    manifests = {posixpath.dirname(p): blobs[p] for p in manifest_paths}
    rs_sources = {p: blobs[p] for p in rs_paths}
    return select_paths(changed, manifests, rs_sources)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Select recant CI suites for a diff.")
    parser.add_argument(
        "--base",
        default=os.environ.get("PLAYBOOK_BASE") or "origin/main",
        help="Base git ref (default: $PLAYBOOK_BASE or origin/main)",
    )
    parser.add_argument(
        "--root",
        default=".",
        help="Repository root directory (default: current directory)",
    )
    args = parser.parse_args(argv)
    try:
        sel = select_from_repo(args.root, args.base)
    except Exception as exc:
        print(f"ci_select.py: {exc}", file=sys.stderr)
        return 1
    print(json.dumps(sel, separators=(",", ":")))
    return 0


if __name__ == "__main__":
    sys.exit(main())
