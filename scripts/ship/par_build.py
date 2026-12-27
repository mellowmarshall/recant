"""Single-pass Cargo test build planner for `par-test.py` (#2653).

Expands scoped package/target selections via `cargo metadata` and packs
collision-free packages into minimal `cargo test --no-run` invocations so Cargo
overlaps independent crate compiles across one DAG instead of serializing per
narrowed package.
"""

from __future__ import annotations

import json
import subprocess
from dataclasses import dataclass
from pathlib import Path
from typing import Callable


@dataclass(frozen=True)
class PkgTargets:
    lib_name: str | None
    tests: frozenset[str]
    bins: frozenset[str]

    @property
    def has_lib(self) -> bool:
        return self.lib_name is not None


@dataclass(frozen=True)
class BuildSpec:
    cmd: list[str]
    allowed_keys: frozenset[tuple[str, str, str]] | None
    invariants_only_key: tuple[str, str, str] | None = None


def load_workspace_targets(
    cwd: Path | None = None,
) -> dict[str, PkgTargets] | None:
    """Return {pkg_name: PkgTargets} for default-feature testable targets, or None."""
    try:
        raw = subprocess.check_output(
            ["cargo", "metadata", "--no-deps", "--locked", "--format-version", "1"],
            cwd=str(cwd) if cwd is not None else None,
            stderr=subprocess.DEVNULL,
            text=True,
            timeout=30,
        )
        meta = json.loads(raw)
    except (OSError, subprocess.SubprocessError, ValueError):
        return None
    out: dict[str, PkgTargets] = {}
    for pkg in meta.get("packages", ()):
        name = str(pkg.get("name", ""))
        if not name:
            continue
        lib_name: str | None = None
        tests: set[str] = set()
        bins: set[str] = set()
        for tgt in pkg.get("targets", ()):
            if tgt.get("required-features"):
                continue
            if tgt.get("test") is False:
                continue
            kinds = set(tgt.get("kind") or ())
            tname = str(tgt.get("name", ""))
            if not tname:
                continue
            if "lib" in kinds or "proc-macro" in kinds:
                lib_name = tname
            elif "test" in kinds:
                tests.add(tname)
            elif "bin" in kinds:
                bins.add(tname)
        out[name] = PkgTargets(
            lib_name=lib_name,
            tests=frozenset(tests),
            bins=frozenset(bins),
        )
    return out


def _artifact_kind(kinds: list[str]) -> str:
    if "test" in kinds:
        return "test"
    if "bin" in kinds:
        return "bin"
    return "lib"


def filter_artifacts(
    binaries: list[dict[str, object]],
    allowed_keys: frozenset[tuple[str, str, str]] | None,
    invariants_only_key: tuple[str, str, str] | None,
) -> list[dict[str, object]]:
    out: list[dict[str, object]] = []
    for item in binaries:
        pkg = str(item.get("pkg", ""))
        tgt = str(item.get("target", ""))
        kind = _artifact_kind(list(item.get("kind") or []))
        key = (pkg, kind, tgt)
        if allowed_keys is not None and key not in allowed_keys:
            continue
        if invariants_only_key is not None and key == invariants_only_key:
            item = dict(item)
            item["invariants_only"] = True
        out.append(item)
    return out


def _can_merge(
    group_pkgs: list[str],
    group_lib: bool,
    group_tests: set[str],
    group_bins: set[str],
    pkg: str,
    want_lib: bool,
    want_tests: set[str],
    want_bins: set[str],
    meta: dict[str, PkgTargets],
    wanted: dict[str, tuple[bool, set[str], set[str]]],
    invariant_pkg: str,
) -> bool:
    """True when merging `pkg` into `group_pkgs` compiles zero unwanted heavy targets."""
    p_avail = meta[pkg]
    # Check --test collisions in both directions.
    if (group_tests & p_avail.tests) - want_tests:
        return False
    # Check --bin collisions in both directions.
    if (group_bins & p_avail.bins) - want_bins:
        return False
    for existing in group_pkgs:
        e_avail = meta[existing]
        e_lib, e_tests, e_bins = wanted[existing]
        if (want_tests & e_avail.tests) - e_tests:
            return False
        if (want_bins & e_avail.bins) - e_bins:
            return False
        # Avoid compiling an unwanted non-trivial --lib test harness; allow
        # `invariant_pkg` (`recant-meter-budgets`, tiny lib) to piggyback on a
        # group's `--lib` flag so invariants compile in the same Cargo DAG.
        if want_lib and not e_lib and e_avail.has_lib and existing != invariant_pkg:
            return False
    if group_lib and not want_lib and p_avail.has_lib and pkg != invariant_pkg:
        return False
    return True


def _fallback_specs(
    packages: list[str],
    narrow: dict[str, list[str]],
    tested_bin_pkgs: frozenset[tuple[str, str]],
    invariant_pkg: str,
    invariant_target: str,
) -> list[BuildSpec]:
    specs: list[BuildSpec] = []
    full_pkgs = [p for p in packages if p not in narrow]
    if full_pkgs:
        cmd = ["cargo", "test"]
        for pkg in full_pkgs:
            cmd.extend(["-p", pkg])
        cmd.extend(["--tests", "--locked", "--no-run", "--message-format=json"])
        specs.append(BuildSpec(cmd=cmd, allowed_keys=None))
    for pkg in packages:
        if pkg not in narrow:
            continue
        lib_name = pkg.replace("-", "_")
        cmd = ["cargo", "test", "-p", pkg]
        selected_any = False
        for tgt in narrow[pkg]:
            if tgt == lib_name:
                cmd.append("--lib")
                selected_any = True
            elif (pkg, tgt) in tested_bin_pkgs:
                cmd.extend(["--bin", tgt])
                selected_any = True
            else:
                cmd.extend(["--test", tgt])
                selected_any = True
        if selected_any:
            cmd.extend(["--locked", "--no-run", "--message-format=json"])
            specs.append(BuildSpec(cmd=cmd, allowed_keys=None))
    inv_included = invariant_pkg in full_pkgs or (
        invariant_pkg in narrow and invariant_target in narrow[invariant_pkg]
    )
    if not inv_included:
        specs.append(
            BuildSpec(
                cmd=[
                    "cargo",
                    "test",
                    "-p",
                    invariant_pkg,
                    "--test",
                    invariant_target,
                    "--locked",
                    "--no-run",
                    "--message-format=json",
                ],
                allowed_keys=frozenset({(invariant_pkg, "test", invariant_target)}),
                invariants_only_key=(invariant_pkg, "test", invariant_target),
            )
        )
    return specs


def plan_scoped_builds(
    packages: list[str],
    targets: dict[str, list[str]] | None,
    tested_bin_pkgs: frozenset[tuple[str, str]],
    invariant_pkg: str,
    invariant_target: str,
    meta_loader: Callable[[], dict[str, PkgTargets] | None] = load_workspace_targets,
) -> list[BuildSpec]:
    """Build minimal collision-free `cargo test --no-run` specs for a scoped run."""
    narrow = targets or {}
    meta = meta_loader()
    needed_pkgs = set(packages) | {invariant_pkg}
    if meta is None or not needed_pkgs.issubset(meta):
        return _fallback_specs(packages, narrow, tested_bin_pkgs, invariant_pkg, invariant_target)

    wanted: dict[str, tuple[bool, set[str], set[str]]] = {}
    invariants_explicit = False
    for pkg in sorted(set(packages)):
        avail = meta[pkg]
        if pkg not in narrow:
            w_lib = avail.has_lib
            w_tests = set(avail.tests)
            w_bins = {b for b in avail.bins if (pkg, b) in tested_bin_pkgs}
        else:
            lib_name = avail.lib_name or pkg.replace("-", "_")
            w_lib = False
            w_tests = set()
            w_bins = set()
            for tgt in narrow[pkg]:
                if tgt == lib_name:
                    if not avail.has_lib:
                        return _fallback_specs(
                            packages, narrow, tested_bin_pkgs, invariant_pkg, invariant_target
                        )
                    w_lib = True
                elif (pkg, tgt) in tested_bin_pkgs:
                    if tgt not in avail.bins:
                        return _fallback_specs(
                            packages, narrow, tested_bin_pkgs, invariant_pkg, invariant_target
                        )
                    w_bins.add(tgt)
                elif tgt in avail.tests:
                    w_tests.add(tgt)
                else:
                    # Fail closed to per-package Cargo invocation on unknown targets.
                    return _fallback_specs(
                        packages, narrow, tested_bin_pkgs, invariant_pkg, invariant_target
                    )
        if pkg == invariant_pkg and invariant_target in w_tests:
            invariants_explicit = True
        if w_lib or w_tests or w_bins:
            wanted[pkg] = (w_lib, w_tests, w_bins)

    inv_only_key: tuple[str, str, str] | None = None
    if not invariants_explicit and invariant_target in meta[invariant_pkg].tests:
        inv_only_key = (invariant_pkg, "test", invariant_target)
        if invariant_pkg in wanted:
            w_lib, w_tests, w_bins = wanted[invariant_pkg]
            wanted[invariant_pkg] = (w_lib, w_tests | {invariant_target}, w_bins)
        else:
            wanted[invariant_pkg] = (False, {invariant_target}, set())

    if not wanted:
        return []

    # Greedy bin-packing into minimal collision-free Cargo invocations.
    groups: list[tuple[list[str], bool, set[str], set[str]]] = []
    for pkg in sorted(wanted):
        w_lib, w_tests, w_bins = wanted[pkg]
        placed = False
        for idx, (g_pkgs, g_lib, g_tests, g_bins) in enumerate(groups):
            if _can_merge(
                g_pkgs, g_lib, g_tests, g_bins, pkg, w_lib, w_tests, w_bins, meta, wanted, invariant_pkg
            ):
                g_pkgs.append(pkg)
                groups[idx] = (g_pkgs, g_lib or w_lib, g_tests | w_tests, g_bins | w_bins)
                placed = True
                break
        if not placed:
            groups.append(([pkg], w_lib, set(w_tests), set(w_bins)))

    specs: list[BuildSpec] = []
    for g_pkgs, g_lib, g_tests, g_bins in groups:
        cmd = ["cargo", "test"]
        for pkg in g_pkgs:
            cmd.extend(["-p", pkg])
        if g_lib:
            cmd.append("--lib")
        for tgt in sorted(g_tests):
            cmd.extend(["--test", tgt])
        for bname in sorted(g_bins):
            cmd.extend(["--bin", bname])
        cmd.extend(["--locked", "--no-run", "--message-format=json"])

        allowed: set[tuple[str, str, str]] = set()
        for pkg in g_pkgs:
            w_lib, w_tests, w_bins = wanted[pkg]
            if w_lib:
                allowed.add((pkg, "lib", meta[pkg].lib_name or pkg.replace("-", "_")))
            for tgt in w_tests:
                allowed.add((pkg, "test", tgt))
            for bname in w_bins:
                allowed.add((pkg, "bin", bname))
        group_inv_key = inv_only_key if (inv_only_key is not None and inv_only_key in allowed) else None
        specs.append(
            BuildSpec(
                cmd=cmd,
                allowed_keys=frozenset(allowed),
                invariants_only_key=group_inv_key,
            )
        )
    return specs
