import posixpath

from ci_select_graph import (
    HEADER_RE,
    PATH_RE,
    TIER2_MARKER,
    TIER3_PREFIX,
    WORKSPACE_DEP_RE,
    header_segments,
    longest_manifest,
    strip_comment,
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
SPEC_SEEDS: dict[str, tuple[str, ...]] = {
    "spec/core/": (
        "crates/recant-ast",
        "crates/recant-syntax",
        "crates/recant-mir",
        "crates/recant-smt",
    ),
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


def ordered_suites(suites: set[str]) -> list[str]:
    return [f"{t}-{k}" for t in TIERS if t in suites for k in range(2)]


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


def closure_dirs(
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
