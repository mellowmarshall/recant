"""Static crate graph, cross-crate file inclusions, and hub-target scoping (#2632).

Extracted from `ci_select.py` to keep graph parsing, static `#[path]` /
`include*!` / `mod` dependency tracking, `opt-in` `[[test]]` filtering, and
sound hub-crate test-target narrowing compact and testable.
"""

from __future__ import annotations

import posixpath
import re

HEADER_RE = re.compile(r"^\s*\[{1,2}\s*(.+?)\s*\]{1,2}\s*$")
PATH_RE = re.compile(r'\bpath\s*=\s*"([^"]+)"')
PKG_NAME_RE = re.compile(r'^\s*name\s*=\s*"([^"]+)"')
REQ_FEATURES_RE = re.compile(r"^\s*required-features\s*=\s*\[(.*)\]\s*$")
WORKSPACE_DEP_RE = re.compile(r"\bworkspace\s*=\s*true\b")
PATH_ATTR_RE = re.compile(r'#\[path\s*=\s*"([^"]+)"\s*\]')
LEADING_ATTRS_RE = re.compile(r"^(?:#\[[^\]]*\]\s*)+")
INCLUDE_MACRO_RE = re.compile(
    r'include(?:_str|_bytes)?!\s*\(\s*(?:concat!\s*\(\s*)?"([^"]+)"'
)
CROSS_CRATE_TEST_REF_RE = re.compile(
    r'"(?:\{\})?/?(?:\.\./)+(recant-[a-z0-9-]+/tests(?:/[^"{}\s]+)?)"'
    r'|"(crates/recant-[a-z0-9-]+/tests(?:/[^"{}\s]+)?)"'
)
MOD_DECL_RE = re.compile(r"^\s*(?:pub(?:\s*\([^)]*\))?\s+)?mod\s+([A-Za-z_][A-Za-z0-9_]*)\s*;")
TIER2_MARKER = '#[ignore = "tier2"]'
TIER3_PREFIX = '#[ignore = "needs Z3'

# Sound target-level narrowing when a single mid/leaf crate changes and feeds
# into a multi-binary hub crate (`recant-cli` or `recant-smt`). Verified by
# `test_ci_select_graph.py` against direct imports, transitive hub library
# modules, and CLI subcommand callers so no cross-crate usage can bypass tests.
HUB_NARROWING: dict[str, dict[str, tuple[str, ...]]] = {
    "crates/recant-fmt": {
        "crates/recant-cli": ("recant_cli", "cli_fmt", "cli_bindgen_cgen", "cli_stdlib", "cli"),
    },
    "crates/recant-onnx": {
        "crates/recant-cli": ("recant_cli", "cli_netlist_onnx", "cli_stdlib"),
    },
    "crates/recant-netlist": {
        "crates/recant-smt": ("recant_smt", "certs_cgen_netlist"),
        "crates/recant-cli": ("recant_cli", "cli_netlist_onnx", "cli"),
    },
    "crates/recant-cgen": {
        "crates/recant-smt": ("recant_smt", "certs_cgen_netlist"),
        "crates/recant-cli": (
            "recant_cli",
            "cli_bindgen_cgen",
            "cli_selfhost",
            "cli_stdlib",
            "cli_prove",
            "cli",
        ),
    },
    "crates/recant-core-model": {
        "crates/recant-cli": ("recant_cli", "cli", "cli_prove", "cli_stdlib"),
    },
    "crates/recant-spice": {
        "crates/recant-smt": ("recant_smt", "certs_cgen_netlist"),
        "crates/recant-cli": (
            "recant_cli",
            "cli",
            "cli_fmt",
            "cli_netlist_onnx",
            "cli_prove",
            "cli_stdlib",
        ),
    },
    "crates/recant-engine": {
        "crates/recant-cli": ("recant_cli", "cli_fmt", "cli_stdlib", "cli"),
    },
    "crates/recant-baseline": {
        "crates/recant-cli": ("recant_cli", "cli_prove", "cli_stdlib", "cli"),
    },
    "crates/recant-baseline/firmware": {
        "crates/recant-cli": ("recant_cli", "cli_prove", "cli_stdlib", "cli"),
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


def opt_in_test_targets(manifest_text: str) -> set[str]:
    """Return `[[test]]` target names in Cargo.toml gated by `required-features`."""
    gated: set[str] = set()
    in_test = False
    cur_name: str | None = None
    has_req = False

    def flush() -> None:
        if in_test and cur_name and has_req:
            gated.add(cur_name)

    for raw in manifest_text.splitlines():
        line = strip_comment(raw).strip()
        if not line:
            continue
        m = HEADER_RE.match(line)
        if m:
            flush()
            in_test = header_segments(m.group(1)) == ["test"]
            cur_name = None
            has_req = False
            continue
        if not in_test:
            continue
        nm = PKG_NAME_RE.match(line)
        if nm:
            cur_name = nm.group(1)
            continue
        rm = REQ_FEATURES_RE.match(line)
        if rm and rm.group(1).strip():
            has_req = True
    flush()
    return gated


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


def target_of_rs(
    path: str,
    owner: str,
    pkg: str,
    rs_sources: dict[str, str] | None = None,
    opt_in_targets: set[str] | None = None,
) -> str | None:
    """Return the Cargo test target name owning `path` under `owner`, or None if shared/opt-in/unknown."""
    prefix = owner + "/"
    if not path.startswith(prefix):
        return None
    rel = path[len(prefix):]
    if rel.startswith("src/"):
        return pkg.replace("-", "_")
    if rel.startswith("tests/"):
        rest = rel[len("tests/"):]
        if "/" not in rest:
            if not rest.endswith(".rs"):
                return None
            tgt = rest[:-3]
            if opt_in_targets and tgt in opt_in_targets:
                return None
            return tgt
        first = rest.split("/", 1)[0]
        if opt_in_targets and first in opt_in_targets:
            return None
        if rs_sources is not None:
            # Only treat `tests/<dir>/...` as Cargo integration target `<dir>`
            # when an actual Cargo test root (`tests/<dir>/main.rs` or
            # `tests/<dir>.rs`) exists; helper directories fail closed to None.
            has_root = (
                f"{owner}/tests/{first}/main.rs" in rs_sources
                or f"{owner}/tests/{first}.rs" in rs_sources
            )
            return first if has_root else None
        if first in ("common", "certs_common", "support", "fixtures", "fixture", "data", "programs", "cost"):
            return None
        return first
    return None


def _is_mod_root(src_path: str) -> bool:
    base = posixpath.basename(src_path)
    if base in ("lib.rs", "main.rs", "mod.rs"):
        return True
    # Standalone `tests/<name>.rs` integration roots resolve `mod foo;` under `tests/`.
    parts = src_path.split("/")
    return len(parts) >= 2 and parts[-2] == "tests"


def build_inclusion_readers(rs_sources: dict[str, str]) -> dict[str, set[str]]:
    """Map included file/dir path -> set of .rs files referencing it via #[path]/include*!/mod/CARGO_MANIFEST_DIR."""
    readers: dict[str, set[str]] = {}
    for src_path, text in rs_sources.items():
        has_path_or_mod = "#[path" in text or "mod " in text or "mod\t" in text
        has_include = "include" in text and "!" in text
        has_cross_test = "/tests" in text
        if not (has_path_or_mod or has_include or has_cross_test):
            continue

        base_dir = posixpath.dirname(src_path)
        stem = posixpath.basename(src_path).removesuffix(".rs")
        sub_dir = base_dir if _is_mod_root(src_path) else posixpath.join(base_dir, stem)

        need_code_text = has_include or has_cross_test
        code_lines: list[str] = []
        pending_path: str | None = None
        for raw in text.splitlines():
            line = raw.strip()
            if not line or line.startswith("//"):
                continue
            if need_code_text:
                code_lines.append(line)
            if not has_path_or_mod:
                continue
            if "#[path" in line:
                pm = PATH_ATTR_RE.search(line)
                if pm:
                    pending_path = pm.group(1)
            if "mod " in line or "mod\t" in line:
                rest = LEADING_ATTRS_RE.sub("", line).strip() if line.startswith("#[") else line
                if not rest:
                    continue
                mm = MOD_DECL_RE.match(rest)
                if mm:
                    mod_name = mm.group(1)
                    if pending_path is not None:
                        rel = pending_path
                        pending_path = None
                        if "{" not in rel and "}" not in rel:
                            for anchor in (base_dir, sub_dir):
                                cand = posixpath.normpath(posixpath.join(anchor, rel))
                                if not cand.startswith("..") and (cand in rs_sources or anchor == base_dir):
                                    readers.setdefault(cand, set()).add(src_path)
                                    if cand in rs_sources:
                                        break
                    else:
                        for cand in (
                            posixpath.normpath(posixpath.join(sub_dir, f"{mod_name}.rs")),
                            posixpath.normpath(posixpath.join(sub_dir, mod_name, "mod.rs")),
                        ):
                            if not cand.startswith("..") and cand in rs_sources:
                                readers.setdefault(cand, set()).add(src_path)
                                break
                    continue
            if pending_path is not None and (
                not line.startswith("#[") or LEADING_ATTRS_RE.sub("", line).strip()
            ):
                pending_path = None

        if need_code_text:
            code_text = "\n".join(code_lines)
            if has_include:
                for im in INCLUDE_MACRO_RE.finditer(code_text):
                    rel = im.group(1)
                    if "{" not in rel and "}" not in rel:
                        target = posixpath.normpath(posixpath.join(base_dir, rel)).rstrip("/")
                        if target and not target.startswith(".."):
                            readers.setdefault(target, set()).add(src_path)

            if has_cross_test:
                for cm in CROSS_CRATE_TEST_REF_RE.finditer(code_text):
                    rel_ref = cm.group(1)
                    abs_ref = cm.group(2)
                    target = posixpath.normpath(abs_ref if abs_ref else f"crates/{rel_ref}").rstrip("/")
                    if target and not target.startswith(".."):
                        readers.setdefault(target, set()).add(src_path)
    return readers


def build_target_suites(
    manifests: dict[str, str],
    rs_sources: dict[str, str],
) -> dict[str, dict[str, set[str]]]:
    """Map crate_dir -> {target_name: set of tiers ('tier1'|'tier2'|'tier3')}."""
    manifest_dirs = set(manifests)
    pkg_names = {d: package_name(txt, d) for d, txt in manifests.items()}
    opt_in_by_crate = {d: opt_in_test_targets(txt) for d, txt in manifests.items()}
    out: dict[str, dict[str, set[str]]] = {d: {} for d in manifest_dirs}
    for path, text in rs_sources.items():
        owner = longest_manifest(path, manifest_dirs)
        if owner is None:
            continue
        tgt = target_of_rs(path, owner, pkg_names[owner], rs_sources, opt_in_by_crate[owner])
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
