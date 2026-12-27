"""Static crate graph, cross-crate file inclusions, and hub-target scoping (#2632).

Extracted from `ci_select.py` to keep graph parsing, static `#[path]` /
`include*!` dependency tracking, and sound hub-crate test-target narrowing
compact and testable.
"""

from __future__ import annotations

import posixpath
import re

HEADER_RE = re.compile(r"^\s*\[{1,2}\s*(.+?)\s*\]{1,2}\s*$")
PATH_RE = re.compile(r'\bpath\s*=\s*"([^"]+)"')
PKG_NAME_RE = re.compile(r'^\s*name\s*=\s*"([^"]+)"')
WORKSPACE_DEP_RE = re.compile(r"\bworkspace\s*=\s*true\b")
INCLUDE_REF_RE = re.compile(
    r'(?:#\[path\s*=\s*|include(?:_str|_bytes)?!\(\s*)"([^"]+)"'
)
TIER2_MARKER = '#[ignore = "tier2"]'
TIER3_PREFIX = '#[ignore = "needs Z3'

# Sound target-level narrowing when a single mid/leaf crate changes and feeds
# into a multi-binary hub crate (`recant-cli` or `recant-smt`). Verified by
# `test_ci_select.py` against all actual `src/` and `tests/` imports so no new
# cross-crate usage can bypass tests silently.
HUB_NARROWING: dict[str, dict[str, tuple[str, ...]]] = {
    "crates/recant-fmt": {
        "crates/recant-cli": ("recant_cli", "cli_fmt", "cli_bindgen_cgen", "cli_stdlib", "cli"),
    },
    "crates/recant-onnx": {
        "crates/recant-cli": ("recant_cli", "cli_netlist_onnx"),
    },
    "crates/recant-netlist": {
        "crates/recant-smt": ("recant_smt", "certs_cgen_netlist"),
        "crates/recant-cli": ("recant_cli", "cli_netlist_onnx", "cli"),
    },
    "crates/recant-cgen": {
        "crates/recant-smt": ("recant_smt", "certs_cgen_netlist"),
        "crates/recant-cli": ("recant_cli", "cli_bindgen_cgen", "cli_selfhost", "cli_prove", "cli"),
    },
    "crates/recant-spice": {
        "crates/recant-smt": ("recant_smt", "certs_cgen_netlist"),
    },
    "crates/recant-engine": {
        "crates/recant-cli": ("recant_cli", "cli_stdlib", "cli"),
    },
    "crates/recant-baseline": {
        "crates/recant-cli": ("recant_cli", "cli_prove", "cli"),
    },
    "crates/recant-baseline/firmware": {
        "crates/recant-cli": ("recant_cli", "cli_prove", "cli"),
    },
    "crates/recant-opt": {
        "crates/recant-smt": ("recant_smt", "certs", "certs_opt", "rewrite_cert_incremental"),
    },
    "crates/recant-energy": {
        "crates/recant-smt": ("recant_smt", "certs", "certs_cgen_netlist", "certs_opt", "rewrite_cert_incremental"),
    },
    "crates/recant-sim": {
        "crates/recant-smt": ("recant_smt", "certs", "certs_cgen_netlist", "certs_opt", "rewrite_cert_incremental"),
    },
}


def strip_comment(line: str) -> str:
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


def header_segments(header: str) -> list[str]:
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


def package_name(manifest_text: str, fallback: str) -> str:
    in_pkg = False
    for raw in manifest_text.splitlines():
        line = strip_comment(raw).strip()
        if not line:
            continue
        m = HEADER_RE.match(line)
        if m:
            in_pkg = header_segments(m.group(1)) == ["package"]
            continue
        if in_pkg:
            nm = PKG_NAME_RE.match(line)
            if nm:
                return nm.group(1)
    return posixpath.basename(fallback)


def longest_manifest(path: str, manifest_dirs: set[str]) -> str | None:
    cur = posixpath.dirname(path)
    while cur:
        if cur in manifest_dirs:
            return cur
        parent = posixpath.dirname(cur)
        if parent == cur:
            break
        cur = parent
    return None


def target_of_rs(path: str, owner: str, pkg: str) -> str | None:
    """Return the Cargo test target name owning `path` under `owner`, or None if shared/unknown."""
    prefix = owner + "/"
    if not path.startswith(prefix):
        return None
    rel = path[len(prefix):]
    if rel.startswith("src/"):
        return pkg.replace("-", "_")
    if rel.startswith("tests/"):
        rest = rel[len("tests/"):]
        if "/" not in rest:
            return rest[:-3] if rest.endswith(".rs") else None
        first = rest.split("/", 1)[0]
        if first in ("common", "certs_common", "support", "fixtures", "data", "programs", "cost"):
            return None
        return first
    return None


def build_inclusion_readers(rs_sources: dict[str, str]) -> dict[str, set[str]]:
    """Map included file path -> set of .rs files referencing it via #[path]/include*!."""
    readers: dict[str, set[str]] = {}
    for src_path, text in rs_sources.items():
        base_dir = posixpath.dirname(src_path)
        for m in INCLUDE_REF_RE.finditer(text):
            rel = m.group(1)
            if "{" in rel or "}" in rel:
                continue
            target = posixpath.normpath(posixpath.join(base_dir, rel))
            if not target.startswith(".."):
                readers.setdefault(target, set()).add(src_path)
    return readers


def build_target_suites(
    manifests: dict[str, str],
    rs_sources: dict[str, str],
) -> dict[str, dict[str, set[str]]]:
    """Map crate_dir -> {target_name: set of tiers ('tier1'|'tier2'|'tier3')}."""
    manifest_dirs = set(manifests)
    pkg_names = {d: package_name(txt, d) for d, txt in manifests.items()}
    out: dict[str, dict[str, set[str]]] = {d: {} for d in manifest_dirs}
    for path, text in rs_sources.items():
        owner = longest_manifest(path, manifest_dirs)
        if owner is None:
            continue
        tgt = target_of_rs(path, owner, pkg_names[owner])
        if tgt is None:
            continue
        suites = out[owner].setdefault(tgt, {"tier1"})
        if TIER2_MARKER in text:
            suites.add("tier2")
        if TIER3_PREFIX in text:
            suites.add("tier3")
    return out


def is_test_only_path(path: str, owner: str) -> bool:
    """True when `path` sits under `owner/tests/`, `benches/`, or `examples/`."""
    prefix = owner + "/"
    if not path.startswith(prefix):
        return False
    rel = path[len(prefix):]
    return rel.startswith(("tests/", "benches/", "examples/"))
