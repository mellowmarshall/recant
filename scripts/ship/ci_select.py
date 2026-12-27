#!/usr/bin/env python3
"""Adaptive CI suite selector and planner for recant (PLAYBOOK §14, #750, #2632).

Reads committed changes from `git diff --name-only --no-renames -z <base>...HEAD`
(defaulting `<base>` to `$PLAYBOOK_BASE` or `origin/main`), builds the workspace
crate reverse-dependency graph, cross-crate static inclusion map, and target
tier inventory directly from tracked files at `HEAD`, and prints exactly one
JSON line on stdout:

    {"suites": ["tier1-0", ...], "full": bool, "packages": [...], "targets": {...}, "reason": "..."}

With `--plan`, reads changed file paths on stdin (one per line) and emits the
PLAYBOOK §14.2 planner JSON (`{"checks": [{"name", "tier", "always"}]}`) used
by `playbook ci-probes`.
"""

from __future__ import annotations

import argparse
import json
import os
import posixpath
import subprocess
import sys

from ci_select_budgets import (
    diff_budget_targets,
    is_per_crate_budget_path,
    read_merge_base_budget_blobs,
)
from ci_select_graph import (
    HEADER_RE,
    HUB_NARROWING,
    PATH_RE,
    TIER2_MARKER,
    TIER3_PREFIX,
    WORKSPACE_DEP_RE,
    build_inclusion_readers,
    build_target_suites,
    header_segments,
    is_test_only_path,
    longest_manifest,
    opt_in_test_targets,
    package_name,
    strip_comment,
    target_of_rs,
)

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


def _package_name(manifest_text: str, fallback: str) -> str:
    return package_name(manifest_text, fallback)


def _longest_manifest(path: str, manifest_dirs: set[str]) -> str | None:
    return longest_manifest(path, manifest_dirs)


def _is_dep_section(header: str) -> bool:
    segs = header_segments(header)
    return any(
        s in ("dependencies", "dev-dependencies", "build-dependencies") for s in segs
    )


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
        parent = longest_manifest(d, manifest_dirs - {d})
        if parent is not None:
            normal_rev_deps[d].add(parent)

    for d, text in manifests.items():
        in_dep = False
        is_dev = False
        for raw in text.splitlines():
            line = strip_comment(raw).strip()
            if not line:
                continue
            m = HEADER_RE.match(line)
            if m:
                in_dep = _is_dep_section(m.group(1))
                is_dev = "dev-dependencies" in header_segments(m.group(1))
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
        owner = longest_manifest(path, manifest_dirs)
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


def _ordered(suites: set[str]) -> list[str]:
    return [f"{t}-{k}" for t in TIERS if t in suites for k in range(2)]


def prepare_graph(
    manifests: dict[str, str],
    rs_sources: dict[str, str],
) -> tuple[
    tuple[dict[str, set[str]], dict[str, set[str]], dict[str, set[str]], set[str]],
    dict[str, dict[str, set[str]]],
    dict[str, set[str]],
]:
    return (
        build_graph(manifests, rs_sources),
        build_target_suites(manifests, rs_sources),
        build_inclusion_readers(rs_sources),
    )


def select_paths(
    changed: list[str],
    manifests: dict[str, str],
    rs_sources: dict[str, str],
    precomputed: tuple[object, ...] | None = None,
    budget_base_blobs: dict[str, str] | None = None,
) -> dict[str, object]:
    """Compute the selection dict for CHANGED paths against the HEAD crate graph."""
    if not changed:
        return {"suites": [], "full": False, "packages": [], "reason": "no changes"}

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

    if precomputed is not None:
        graph, target_suites, inclusion_readers = precomputed  # type: ignore[misc]
    else:
        graph, target_suites, inclusion_readers = prepare_graph(manifests, rs_sources)
    normal_rev_deps, dev_rev_deps, direct_suites, has_workspace_dep = graph
    manifest_dirs = set(manifests)
    pkg_names = {d: package_name(txt, d) for d, txt in manifests.items()}
    opt_in_by_crate = {d: opt_in_test_targets(txt) for d, txt in manifests.items()}

    # selected_targets[crate_dir] == None means ALL targets in crate_dir;
    # a set[str] means ONLY those specific Cargo targets in crate_dir.
    selected_targets: dict[str, set[str] | None] | None = {}
    forced_suites: set[str] = set()
    reasons: list[str] = []

    def add_reason(label: str) -> None:
        if label not in reasons:
            reasons.append(label)

    def select_all(label: str) -> None:
        nonlocal selected_targets
        forced_suites.update(TIERS)
        selected_targets = None
        add_reason(label)

    def add_crate_targets(crate_dir: str, targets: set[str] | None) -> None:
        if selected_targets is None or crate_dir not in manifest_dirs:
            return
        if targets is None:
            selected_targets[crate_dir] = None
            return
        if crate_dir not in selected_targets:
            selected_targets[crate_dir] = set(targets)
        elif selected_targets[crate_dir] is not None:
            selected_targets[crate_dir].update(targets)

    def select_closure(
        seeds: list[str],
        label: str,
        hub_narrow: dict[str, tuple[str, ...]] | None = None,
    ) -> None:
        s_dirs = _closure_dirs(seeds, normal_rev_deps, dev_rev_deps)
        for d in s_dirs:
            if hub_narrow and d in hub_narrow:
                avail = target_suites.get(d, {})
                valid = {t for t in hub_narrow[d] if t in avail}
                # Fail closed to all targets if a declared narrowed target is absent
                # (e.g. synthetic test manifests without split targets).
                if valid and len(valid) == len(hub_narrow[d]):
                    add_crate_targets(d, valid)
                    continue
            add_crate_targets(d, None)
        add_reason(label)

    def select_seeds_or_all(
        seeds: tuple[str, ...],
        label: str,
        hub_narrow: dict[str, tuple[str, ...]] | None = None,
    ) -> None:
        if all(s in manifest_dirs for s in seeds):
            select_closure(list(seeds), label, hub_narrow=hub_narrow)
        else:
            select_all(label)

    def select_including_readers(path: str) -> bool:
        """Transitively select every crate/target whose .rs includes `path` (or an ancestor dir)."""
        src_read = False
        visited: set[str] = {path}
        queue: list[str] = list(inclusion_readers.get(path, ()))
        cur = posixpath.dirname(path)
        while cur:
            queue.extend(inclusion_readers.get(cur, ()))
            parent = posixpath.dirname(cur)
            if parent == cur:
                break
            cur = parent
        while queue:
            reader = queue.pop()
            if reader in visited:
                continue
            visited.add(reader)
            queue.extend(inclusion_readers.get(reader, ()))
            r_owner = longest_manifest(reader, manifest_dirs)
            if r_owner is None:
                continue
            if not is_test_only_path(reader, r_owner):
                src_read = True
                select_closure([r_owner], r_owner.removeprefix("crates/"), HUB_NARROWING.get(r_owner))
            else:
                r_tgt = target_of_rs(reader, r_owner, pkg_names[r_owner], rs_sources, opt_in_by_crate[r_owner])
                avail = target_suites.get(r_owner, {})
                add_crate_targets(r_owner, {r_tgt} if (r_tgt and r_tgt in avail) else None)
        return src_read

    for p in sorted(set(changed)):
        if p in PLAYBOOK_ONLY_FILES or p.startswith(PLAYBOOK_ONLY_PREFIXES):
            continue
        if p.startswith("scripts/fleet/"):
            forced_suites.add("tier1")
            if "crates/recant-meter-budgets" in manifest_dirs:
                inv_avail = "invariants" in target_suites.get("crates/recant-meter-budgets", {})
                add_crate_targets(
                    "crates/recant-meter-budgets",
                    {"invariants"} if inv_avail else None,
                )
            elif "crates/recant-cli" in manifest_dirs:
                # Synthetic fallback when recant-meter-budgets is absent: tier1 only.
                add_crate_targets("crates/recant-cli", set())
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
            doc_narrow = {"crates/recant-cli": ("recant_cli", "cli")}
            select_seeds_or_all(("crates/recant-cli",), p, hub_narrow=doc_narrow)
        elif p == "certs.lock":
            select_closure(["crates/recant-smt"], p)
        elif p == "config/tools-dir":
            select_closure(
                ["crates/recant-spice", "crates/recant-baseline", "crates/recant-smt"],
                p,
            )
        elif (
            spec_prefix := next((sp for sp in SPEC_SEEDS if p.startswith(sp)), None)
        ) is not None:
            select_seeds_or_all(SPEC_SEEDS[spec_prefix], spec_prefix.rstrip("/"))
        elif p.startswith("selfhost/"):
            selfhost_narrow = {"crates/recant-cli": ("cli_selfhost",)}
            select_seeds_or_all(SELFHOST_SEEDS, "selfhost", hub_narrow=selfhost_narrow)
        elif p.startswith("crates/"):
            if has_workspace_dep:
                select_all("workspace-dep-fallback")
                continue
            owner = longest_manifest(p, manifest_dirs)
            if owner is None:
                select_all("unowned-crate-path")
                continue
            # Per-crate budget module under recant-meter-budgets only affects
            # its owning crate (narrowed to the edited test target(s) when a
            # base blob is available, else fail closed to all crate targets).
            if owner == "crates/recant-meter-budgets" and is_per_crate_budget_path(p):
                stem = posixpath.basename(p).removesuffix(".rs").replace("_", "-")
                target_dir = f"crates/recant-{stem}"
                if target_dir in manifest_dirs:
                    add_crate_targets(owner, None)
                    narrow_tgts: set[str] | None = None
                    if budget_base_blobs and p in budget_base_blobs and p in rs_sources:
                        narrow_tgts = diff_budget_targets(
                            budget_base_blobs[p],
                            rs_sources[p],
                            target_dir,
                            pkg_names[target_dir],
                            rs_sources,
                            opt_in_by_crate[target_dir],
                            inclusion_readers,
                        )
                    if narrow_tgts is None:
                        add_crate_targets(target_dir, None)
                    elif narrow_tgts:
                        add_crate_targets(target_dir, narrow_tgts)
                    forced_suites.add("tier1")
                    add_reason(f"recant-meter-budgets/{stem}")
                    continue
            # Test-only files (`crates/<pkg>/tests|benches|examples/...`) do not
            # compile into the library rlib, so unless a `src/` file reads them
            # via `#[path]`/`include*!`, they only affect their own target/crate
            # plus any test file that statically includes them.
            if is_test_only_path(p, owner):
                src_read = select_including_readers(p)
                if src_read:
                    select_closure([owner], owner.removeprefix("crates/"), HUB_NARROWING.get(owner))
                else:
                    tgt = target_of_rs(p, owner, pkg_names[owner], rs_sources, opt_in_by_crate[owner])
                    avail = target_suites.get(owner, {})
                    if tgt and tgt in avail:
                        add_crate_targets(owner, {tgt})
                    else:
                        add_crate_targets(owner, None)
                    add_reason(f"{owner.removeprefix('crates/')}/tests")
                continue
            # Source/manifest edit: also catch any out-of-Cargo-graph #[path] readers
            # (e.g. `recant-smt` testing `recant-engine/src/arx256.rs`).
            select_including_readers(p)
            select_closure([owner], owner.removeprefix("crates/"), HUB_NARROWING.get(owner))
        elif p.endswith(".md"):
            continue
        else:
            select_all(f"unmapped:{p}")

    # Compute required suites from selected crates/targets.
    suites = set(forced_suites)
    if selected_targets is None:
        suites.update(TIERS)
    else:
        for d, tgts in selected_targets.items():
            if tgts is None:
                suites.update(direct_suites[d])
            else:
                avail = target_suites.get(d, {})
                for t in tgts:
                    suites.update(avail.get(t, {"tier1"}))

    ordered = _ordered(suites)
    if not ordered:
        return {"suites": [], "full": False, "packages": [], "reason": "docs/playbook only"}

    shown = reasons[:4]
    suffix = f" (+{len(reasons) - 4} more)" if len(reasons) > 4 else ""
    reason = ", ".join(shown) + suffix
    if selected_targets is None:
        return {"suites": ordered, "full": False, "packages": None, "reason": reason}

    packages = sorted({pkg_names[d] for d in selected_targets if d in pkg_names})
    narrow_targets = {
        pkg_names[d]: sorted(tgts)
        for d, tgts in sorted(selected_targets.items())
        if tgts is not None and len(tgts) > 0 and d in pkg_names
    }
    res: dict[str, object] = {
        "suites": ordered,
        "full": False,
        "packages": packages,
        "reason": reason,
    }
    if narrow_targets:
        res["targets"] = narrow_targets
    return res


def plan_paths(
    changed: list[str],
    manifests: dict[str, str],
    rs_sources: dict[str, str],
    precomputed: tuple[object, ...] | None = None,
) -> dict[str, object]:
    """Emit PLAYBOOK §14.2 planner JSON (`{"checks": [...]}`) for `playbook ci-probes`."""
    sel = select_paths(changed, manifests, rs_sources, precomputed=precomputed)
    checks: list[dict[str, object]] = [{"name": "playbook", "tier": 1, "always": True}]
    tier_map = {"tier1": 1, "tier2": 2, "tier3": 3}
    for suite in sel.get("suites", []):
        s = str(suite)
        tier_num = tier_map.get(s.split("-", 1)[0], 1)
        checks.append({"name": s, "tier": tier_num, "always": False})
    return {"checks": checks}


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


def _read_tree_files(
    root: str, ref: str, paths: list[str], strict: bool = True
) -> dict[str, str]:
    if not paths:
        return {}
    req = "".join(f"{ref}:{p}\n" for p in paths).encode("utf-8")
    raw = _git(root, ["cat-file", "--batch"], stdin=req)
    out: dict[str, str] = {}
    pos = 0
    for p in paths:
        nl = raw.index(b"\n", pos)
        header = raw[pos:nl].decode("utf-8", errors="replace")
        pos = nl + 1
        parts = header.split()
        if len(parts) == 3 and parts[2].isdigit():
            size = int(parts[2])
            body = raw[pos : pos + size]
            pos += size + 1
            if parts[1] == "blob":
                out[p] = body.decode("utf-8", errors="replace")
            elif strict:
                raise RuntimeError(f"git cat-file non-blob {ref}:{p}: {parts[1]}")
        elif strict:
            raise RuntimeError(f"git cat-file missing {ref}:{p}")
    return out


def _read_head_files(root: str, paths: list[str]) -> dict[str, str]:
    return _read_tree_files(root, "HEAD", paths, strict=True)


def _load_head_tree(root: str) -> tuple[dict[str, str], dict[str, str]]:
    tree_raw = _git(root, ["ls-tree", "-r", "-z", "--name-only", "HEAD", "crates"])
    tracked = [x.decode("utf-8", errors="replace") for x in tree_raw.split(b"\0") if x]
    manifest_paths = [p for p in tracked if posixpath.basename(p) == "Cargo.toml"]
    rs_paths = [p for p in tracked if p.endswith(".rs")]
    blobs = _read_head_files(root, manifest_paths + rs_paths)
    manifests = {posixpath.dirname(p): blobs[p] for p in manifest_paths}
    rs_sources = {p: blobs[p] for p in rs_paths}
    return manifests, rs_sources


def select_from_repo(root: str, base: str) -> dict[str, object]:
    diff_raw = _git(root, ["diff", "--name-only", "--no-renames", "-z", f"{base}...HEAD"])
    changed = [x.decode("utf-8", errors="replace") for x in diff_raw.split(b"\0") if x]
    manifests, rs_sources = _load_head_tree(root)
    budget_base_blobs = read_merge_base_budget_blobs(root, base, changed, _git, _read_tree_files)
    return select_paths(changed, manifests, rs_sources, budget_base_blobs=budget_base_blobs)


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
    parser.add_argument(
        "--plan",
        action="store_true",
        help="Read changed paths on stdin (one per line) and emit PLAYBOOK §14.2 planner JSON.",
    )
    args = parser.parse_args(argv)
    try:
        if args.plan:
            changed = [line.strip() for line in sys.stdin.read().splitlines() if line.strip()]
            manifests, rs_sources = _load_head_tree(args.root)
            out = plan_paths(changed, manifests, rs_sources)
        else:
            out = select_from_repo(args.root, args.base)
    except Exception as exc:
        print(f"ci_select.py: {exc}", file=sys.stderr)
        return 1
    print(json.dumps(out, separators=(",", ":")))
    return 0


if __name__ == "__main__":
    sys.exit(main())
