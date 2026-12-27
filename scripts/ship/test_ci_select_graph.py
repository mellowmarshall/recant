"""Soundness, transitive inclusion, opt-in target, and probe tests for ci_select_graph (#2632)."""

from __future__ import annotations

import json
import re
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import ci_select  # noqa: E402
import ci_select_graph  # noqa: E402

REPO_ROOT = Path(__file__).resolve().parents[2]


class CiSelectGraphRepoTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls) -> None:
        cls.manifests = {
            str(p.parent.relative_to(REPO_ROOT)): p.read_text(encoding="utf-8")
            for p in (REPO_ROOT / "crates").rglob("Cargo.toml")
        }
        cls.rs_sources = {
            str(p.relative_to(REPO_ROOT)): p.read_text(encoding="utf-8")
            for p in (REPO_ROOT / "crates").rglob("*.rs")
        }
        cls.pre = ci_select.prepare_graph(cls.manifests, cls.rs_sources)

    def _select(self, paths: list[str]) -> dict[str, object]:
        return ci_select.select_paths(paths, self.manifests, self.rs_sources, precomputed=self.pre)

    def test_test_only_isolation_and_non_target_helper_dirs(self) -> None:
        mir_test = self._select(["crates/recant-mir/tests/borrows.rs"])
        self.assertEqual(mir_test["packages"], ["recant-mir"])
        self.assertEqual(mir_test["suites"], ["tier1-0", "tier1-1"])
        self.assertEqual(mir_test.get("targets"), {"recant-mir": ["borrows"]})

        # Non-target helper directories without `tests/<dir>/main.rs` or `tests/<dir>.rs`
        # must fail closed (never emit invalid `--test <helper_dir>`).
        for path, expected_pkg in (
            ("crates/recant-baseline/tests/fixture/near_misses.rs", "recant-baseline"),
            ("crates/recant-workloads/tests/q16_ref/ekf.rs", "recant-workloads"),
            ("crates/recant-workloads/tests/deflate_bits/mod.rs", "recant-workloads"),
            ("crates/recant-workloads/tests/gauss/mod.rs", "recant-workloads"),
        ):
            sel = self._select([path])
            self.assertIn(expected_pkg, sel["packages"], f"{path}: {sel}")
            self.assertNotIn(expected_pkg, sel.get("targets") or {}, f"{path} emitted invalid narrow target: {sel}")

        # `required-features = ["opt-in"]` [[test]] targets must never emit narrow `--test <opt_in>`.
        for path, expected_pkg in (
            ("crates/recant-smt/tests/audit.rs", "recant-smt"),
            ("crates/recant-layout/tests/layout/main.rs", "recant-layout"),
            ("crates/recant-netlist/tests/kernels.rs", "recant-netlist"),
        ):
            sel = self._select([path])
            self.assertIn(expected_pkg, sel["packages"], f"{path}: {sel}")
            self.assertNotIn(expected_pkg, sel.get("targets") or {}, f"{path} emitted opt-in narrow target: {sel}")

    def test_transitive_multi_hop_path_and_mod_inclusions(self) -> None:
        # Direct cross-crate #[path] edit in src still hits recant-smt::certs_backend.
        arx = self._select(["crates/recant-engine/src/arx256.rs"])
        self.assertIn("recant-smt", arx["packages"])
        self.assertIn("certs_backend", (arx.get("targets") or {}).get("recant-smt", []))

        # Multi-hop #[path] + `mod <name>;` chains under recant-lift/tests/support/.
        ir = self._select(["crates/recant-lift/tests/support/ir.rs"])
        self.assertIn("recant-cli", ir["packages"])
        cli_tgts = (ir.get("targets") or {}).get("recant-cli")
        self.assertTrue(cli_tgts is None or ("cli" in cli_tgts and "cli_prove" in cli_tgts), ir)

        for path, required_pkg, require_t3 in (
            ("crates/recant-lift/tests/support/grammar_mutants.rs", "recant-smt", True),
            ("crates/recant-lift/tests/support/x25519_mutants.rs", "recant-smt", True),
            ("crates/recant-lift/tests/support/aimed_meta_body_ir.rs", "recant-smt", True),
            ("crates/recant-lift/tests/support/suite_slice2.rs", "recant-smt", True),
        ):
            sel = self._select([path])
            self.assertIn(required_pkg, sel["packages"], f"{path}: {sel}")
            if require_t3:
                self.assertIn("tier3-0", sel["suites"], f"{path}: {sel}")

        # Multi-line include_str!(concat!(...)) and cross-crate CARGO_MANIFEST_DIR test fixtures.
        for path, required_pkg in (
            ("crates/recant-lift/tests/data/clang_c99/tables_golden.tsv", "recant-cli"),
            ("crates/recant-lift/tests/data/clang_c99/kernels_rv32im.ll", "recant-cli"),
            ("crates/recant-mir/tests/park/call_chain_park.rc", "recant-opt"),
            ("crates/recant-cli/tests/cost/uncall_literal_if.rc", "recant-backend"),
        ):
            sel = self._select([path])
            self.assertIn(required_pkg, sel["packages"], f"{path}: {sel}")

    def test_same_line_attributes_and_path_mod_do_not_drop_or_leak(self) -> None:
        rs = {
            "crates/a/tests/t.rs": (
                '#[path = "../src/x.rs"] mod x;\n'
                "mod y;\n"
                "#[allow(dead_code)] mod z;\n"
                "mod\ttabbed;\n"
                '#[path = "../src/unused.rs"]\n'
                "#[allow(dead_code)] fn not_a_mod() {}\n"
                "mod after_fn;\n"
            ),
            "crates/a/src/x.rs": "",
            "crates/a/src/unused.rs": "",
            "crates/a/tests/y.rs": "",
            "crates/a/tests/z.rs": "",
            "crates/a/tests/tabbed.rs": "",
            "crates/a/tests/after_fn.rs": "",
        }
        readers = ci_select_graph.build_inclusion_readers(rs)
        self.assertIn("crates/a/tests/t.rs", readers.get("crates/a/src/x.rs", set()))
        self.assertIn("crates/a/tests/t.rs", readers.get("crates/a/tests/y.rs", set()))
        self.assertIn("crates/a/tests/t.rs", readers.get("crates/a/tests/z.rs", set()))
        self.assertIn("crates/a/tests/t.rs", readers.get("crates/a/tests/tabbed.rs", set()))
        self.assertIn("crates/a/tests/t.rs", readers.get("crates/a/tests/after_fn.rs", set()))
        self.assertNotIn("crates/a/tests/t.rs", readers.get("crates/a/src/unused.rs", set()))

    def test_hub_narrowing_soundness_including_transitive_cli_callers(self) -> None:
        # Hub narrowing drops Tier 3 Z3 for recant-onnx, recant-fmt, and recant-engine.
        for path, forbidden_suite in (
            ("crates/recant-onnx/src/lib.rs", "tier3-0"),
            ("crates/recant-fmt/src/lib.rs", "tier3-0"),
            ("crates/recant-engine/src/lib.rs", "tier3-0"),
            ("scripts/fleet/env_reads.py", "tier2-0"),
        ):
            sel = self._select([path])
            self.assertNotIn(forbidden_suite, sel["suites"], f"{path}: {sel}")

        # recant-cgen and recant-netlist narrow recant-smt to certs_cgen_netlist only.
        for path in ("crates/recant-cgen/src/lib.rs", "crates/recant-netlist/src/lib.rs"):
            sel = self._select([path])
            self.assertEqual(
                (sel.get("targets") or {}).get("recant-smt"),
                ["certs_cgen_netlist", "recant_smt"],
                f"{path}: {sel}",
            )

        # recant-core-model and recant-spice soundly exclude cli_selfhost and cli_bindgen_cgen.
        for path in ("crates/recant-core-model/src/lib.rs", "crates/recant-spice/src/lib.rs"):
            sel = self._select([path])
            cli_tgts = (sel.get("targets") or {}).get("recant-cli")
            self.assertIsNotNone(cli_tgts, f"{path}: {sel}")
            self.assertNotIn("cli_selfhost", cli_tgts, f"{path}: {sel}")
            self.assertNotIn("cli_bindgen_cgen", cli_tgts, f"{path}: {sel}")
            self.assertIn("cli", cli_tgts, f"{path}: {sel}")
            self.assertIn("cli_prove", cli_tgts, f"{path}: {sel}")
            self.assertIn("cli_stdlib", cli_tgts, f"{path}: {sel}")

        # Build module -> crate dependency maps inside recant-cli/src/,
        # recant-engine/src/, and recant-smt/src/.
        def _mod_deps(crate_src_prefix: str) -> dict[str, set[str]]:
            out: dict[str, set[str]] = {}
            for path, text in self.rs_sources.items():
                if not path.startswith(crate_src_prefix):
                    continue
                rel = path.removeprefix(crate_src_prefix)
                if rel in ("main.rs", "lib.rs") or rel.startswith("bin/"):
                    continue
                mod = rel.removesuffix(".rs").replace("/mod", "").split("/")[0]
                code = "\n".join(l for l in text.splitlines() if not l.lstrip().startswith("//"))
                out.setdefault(mod, set()).update(re.findall(r"\b(recant_[a-z0-9_]+)\b", code))
            return out

        engine_mod_deps = _mod_deps("crates/recant-engine/src/")
        smt_mod_deps = _mod_deps("crates/recant-smt/src/")
        cli_mod_deps = _mod_deps("crates/recant-cli/src/")
        for path, text in self.rs_sources.items():
            if path.startswith("crates/recant-cli/src/"):
                rel = path.removeprefix("crates/recant-cli/src/")
                if rel in ("main.rs", "lib.rs") or rel.startswith("bin/"):
                    continue
                mod = rel.removesuffix(".rs").replace("/mod", "").split("/")[0]
                for em in re.findall(r"recant_engine::([a-z0-9_]+)", text):
                    cli_mod_deps.setdefault(mod, set()).update(engine_mod_deps.get(em, ()))

        # CLI binary subcommands that execute a narrowed crate at runtime.
        cli_subcmds: dict[str, tuple[str, ...]] = {
            "crates/recant-fmt": ('"fmt"', '"fix"'),
            "crates/recant-onnx": ('"onnx"',),
            "crates/recant-netlist": ('"netlist"', '"targets"'),
            "crates/recant-cgen": ('"bindgen"', '"cgen"'),
            "crates/recant-engine": ('"fix"', '"analyze"', '"lint"', '"cost"'),
            "crates/recant-baseline": ('"scorecard"',),
            "crates/recant-core-model": ('"profile"', '"diff"'),
            "crates/recant-spice": (
                '"profile"',
                '"diff"',
                '"netlist"',
                '"targets"',
                '"fix"',
                '"analyze"',
                '"lint"',
                '"cost"',
                '"scorecard"',
            ),
        }

        normal_rev_deps = self.pre[0][0]
        hub_dirs = {"crates/recant-cli", "crates/recant-smt"}

        for src_crate, hub_map in ci_select_graph.HUB_NARROWING.items():
            # Walk the full normal reverse-dependency closure (excluding hub crates
            # themselves) so downstream crates (e.g. recant-spice -> recant-netlist)
            # are audited alongside src_crate. `recant-engine` is audited at module
            # granularity via `engine_mod_deps` unless it is `src_crate` itself.
            closure: set[str] = set()
            stack = [src_crate]
            while stack:
                cur = stack.pop()
                if cur in closure or cur in hub_dirs:
                    continue
                closure.add(cur)
                stack.extend(normal_rev_deps.get(cur, ()))
            whole_crate_closure = closure if src_crate == "crates/recant-engine" else (closure - {"crates/recant-engine"})
            closure_deps = {
                d.removeprefix("crates/").split("/")[0].replace("-", "_") for d in whole_crate_closure
            }
            closure_subcmds = sorted({sub for d in whole_crate_closure for sub in cli_subcmds.get(d, ())})

            for hub_dir, allowed_targets in hub_map.items():
                hub_pkg = ci_select_graph.package_name(self.manifests[hub_dir], hub_dir)
                opt_in = ci_select_graph.opt_in_test_targets(self.manifests[hub_dir])
                for path, text in self.rs_sources.items():
                    if not path.startswith(hub_dir + "/tests/"):
                        continue
                    tgt = ci_select_graph.target_of_rs(path, hub_dir, hub_pkg, self.rs_sources, opt_in)
                    if tgt is None or tgt in allowed_targets:
                        continue
                    code_lines = [line.lstrip() for line in text.splitlines() if not line.lstrip().startswith("//")]
                    code = "\n".join(code_lines)
                    # 1. Direct crate import for src_crate or any downstream crate in its closure.
                    for dep in sorted(closure_deps):
                        if f"{dep}::" in code or f"use {dep};" in code:
                            self.fail(f"{path} directly imports {dep} (via {src_crate}), omitted from HUB_NARROWING[{src_crate!r}][{hub_dir!r}] (target {tgt!r})")
                    # 2. Transitive hub-library module imports and CLI subcommand invocations.
                    if hub_dir == "crates/recant-cli":
                        for cm in re.findall(r"recant_cli::([a-z0-9_]+)", code):
                            hit = closure_deps & cli_mod_deps.get(cm, set())
                            if hit:
                                self.fail(f"{path} calls recant_cli::{cm} -> {sorted(hit)}, omitted from HUB_NARROWING[{src_crate!r}][{hub_dir!r}] (target {tgt!r})")
                        for em in re.findall(r"recant_engine::([a-z0-9_]+)", code):
                            hit = closure_deps & engine_mod_deps.get(em, set())
                            if hit:
                                self.fail(f"{path} calls recant_engine::{em} -> {sorted(hit)}, omitted from HUB_NARROWING[{src_crate!r}][{hub_dir!r}] (target {tgt!r})")
                        for sub in closure_subcmds:
                            if re.search(rf"\[\s*{re.escape(sub)}\b", code):
                                self.fail(f"{path} invokes CLI subcommand {sub} (via {src_crate}), omitted from HUB_NARROWING[{src_crate!r}][{hub_dir!r}] (target {tgt!r})")
                    elif hub_dir == "crates/recant-smt":
                        for sm in re.findall(r"recant_smt::([a-z0-9_]+)", code):
                            hit = closure_deps & smt_mod_deps.get(sm, set())
                            if hit:
                                self.fail(f"{path} calls recant_smt::{sm} -> {sorted(hit)}, omitted from HUB_NARROWING[{src_crate!r}][{hub_dir!r}] (target {tgt!r})")

    def test_playbook_probes_all_pass_against_real_tree(self) -> None:
        pb = json.loads((REPO_ROOT / "playbook.json").read_text(encoding="utf-8"))
        self.assertTrue(pb["ci"].get("adaptive"))
        for probe in pb["ci"].get("probes", []):
            plan = ci_select.plan_paths(probe["files"], self.manifests, self.rs_sources, precomputed=self.pre)
            checks = plan["checks"]
            names = [c["name"] for c in checks]
            max_t = max((c["tier"] for c in checks), default=0)
            if "maxChecks" in probe:
                self.assertLessEqual(len(checks), probe["maxChecks"], f"{probe['name']}: {names}")
            if "maxTier" in probe:
                self.assertLessEqual(max_t, probe["maxTier"], f"{probe['name']}: {names}")
            for req in probe.get("require", []):
                self.assertIn(req, names, f"{probe['name']} missing {req}")
            for forb in probe.get("forbid", []):
                pref = forb[:-1] if forb.endswith("*") else None
                for n in names:
                    if (pref is not None and n.startswith(pref)) or n == forb:
                        self.fail(f"{probe['name']} selected forbidden check {n!r} ({forb!r})")


if __name__ == "__main__":
    unittest.main()
