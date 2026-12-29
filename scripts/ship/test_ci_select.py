"""Unit tests for scripts/ship/ci_select.py (#750)."""

from __future__ import annotations

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import ci_select  # noqa: E402


class CiSelectPureTests(unittest.TestCase):
    def setUp(self) -> None:
        self.manifests = {
            "crates/leaf": '[package]\nname = "leaf"\n',
            "crates/mid": (
                '[package]\nname = "mid"\n'
                '[[bin]]\nname = "tool"\npath = "src/bin/tool.rs"\n'
                '[dependencies]\nleaf = { path = "../leaf" }\n'
            ),
            "crates/top": (
                '[package]\nname = "top"\n'
                '[dev-dependencies]\nmid = { path = "../mid" }\n'
            ),
            "crates/parent": '[package]\nname = "parent"\n',
            "crates/parent/nested": (
                '[package]\nname = "nested"\n'
                '[[bin]]\nname = "fw"\npath = "src/main.rs"\n'
            ),
            "crates/solo": '[package]\nname = "solo"\n',
            "crates/recant-cli": '[package]\nname = "recant-cli"\n',
            "crates/recant-smt": '[package]\nname = "recant-smt"\n',
            "crates/recant-spice": '[package]\nname = "recant-spice"\n',
            "crates/recant-baseline": '[package]\nname = "recant-baseline"\n',
        }
        self.rs_sources = {
            "crates/leaf/src/lib.rs": "#[test]\nfn t1() {}\n",
            "crates/mid/src/lib.rs": '#[test]\n#[ignore = "tier2"]\nfn tier2_m() {}\n',
            "crates/top/tests/z.rs": '#[test]\n#[ignore = "needs Z3: x"]\nfn z() {}\n',
            "crates/parent/tests/p.rs": '#[test]\n#[ignore = "tier2"]\nfn tier2_p() {}\n',
            "crates/parent/nested/src/main.rs": "#[test]\nfn fw() {}\n",
            "crates/solo/src/lib.rs": "#[test]\nfn s() {}\n",
            "crates/recant-cli/tests/c.rs": (
                '#[test]\n#[ignore = "tier2"]\nfn tier2_c() {}\n'
                '#[test]\n#[ignore = "needs Z3"]\nfn z_c() {}\n'
            ),
            "crates/recant-smt/tests/s.rs": (
                '#[test]\n#[ignore = "tier2"]\nfn tier2_s() {}\n'
                '#[test]\n#[ignore = "needs Z3"]\nfn z_s() {}\n'
            ),
            "crates/recant-spice/src/lib.rs": "#[test]\nfn sp() {}\n",
            "crates/recant-baseline/tests/b.rs": '#[test]\n#[ignore = "tier2"]\nfn tier2_b() {}\n',
        }

    def test_editor_changes_keep_rust_scope(self) -> None:
        editor = "editors/tree-sitter-recant/grammar.js"
        selection = ci_select.select_paths([editor], self.manifests, {})
        self.assertEqual(selection["packages"], [])
        self.assertEqual(selection["suites"], [])
        self.assertFalse(selection["full"])
        self.manifests["crates/recant-syntax"] = '[package]\nname = "recant-syntax"\n'
        rust = "crates/recant-syntax/src/lib.rs"
        expected = ci_select.select_paths([rust], self.manifests, self.rs_sources)
        mixed = ci_select.select_paths([editor, rust], self.manifests, self.rs_sources)
        self.assertEqual(mixed, expected)
        self.assertEqual(mixed["packages"], ["recant-syntax"])

    def test_dev_edge_stops_normal_and_dev_propagation(self) -> None:
        self.manifests["crates/consumer"] = (
            '[package]\nname = "consumer"\n[dependencies]\ntop = { path = "../top" }\n'
        )
        self.manifests["crates/dev-consumer"] = (
            '[package]\nname = "dev-consumer"\n'
            '[dev-dependencies]\ntop = { path = "../top" }\n'
        )
        result = ci_select.select_paths(
            ["crates/mid/src/lib.rs"], self.manifests, self.rs_sources
        )
        self.assertEqual(result["packages"], ["mid", "top"])
        result = ci_select.select_paths(
            ["crates/leaf/src/lib.rs"], self.manifests, self.rs_sources
        )
        self.assertEqual(result["packages"], ["leaf", "mid", "top"])

    def test_empty_diff_selects_nothing(self) -> None:
        sel = ci_select.select_paths([], self.manifests, self.rs_sources)
        self.assertEqual(sel["suites"], [])
        self.assertFalse(sel["full"])

    def test_root_pins_trigger_full(self) -> None:
        for pin in (
            "Cargo.toml",
            "Cargo.lock",
            "rust-toolchain.toml",
            ".cargo/config.toml",
        ):
            sel = ci_select.select_paths([pin], self.manifests, self.rs_sources)
            self.assertTrue(sel["full"], pin)
            self.assertEqual(
                sel["suites"],
                ["tier1-0", "tier1-1", "tier2-0", "tier2-1", "tier3-0", "tier3-1"],
                pin,
            )

    def test_markdown_only_diff_selects_nothing_and_mixed_routes_tested_docs(
        self,
    ) -> None:
        md_files = [
            "README.md",
            "spec/lang/README.md",
            "scripts/ship/tiers.md",
            "crates/solo/README.md",
            "crates/top/docs/notes.md",
        ]
        sel = ci_select.select_paths(md_files, self.manifests, self.rs_sources)
        self.assertEqual(sel["suites"], [])
        self.assertFalse(sel["full"])

        # Mixed diffs route spec/ and crate READMEs to their tested closures,
        # while pure prose markdown (root README, tiers.md) stays idle.
        mixed_spec = ci_select.select_paths(
            ["spec/lang/README.md", "scripts/lint/size.py"],
            self.manifests,
            self.rs_sources,
        )
        self.assertEqual(
            mixed_spec["suites"],
            ["tier1-0", "tier1-1", "tier2-0", "tier2-1", "tier3-0", "tier3-1"],
        )
        self.assertFalse(mixed_spec["full"])

        mixed_crate = ci_select.select_paths(
            ["crates/solo/README.md", "scripts/lint/size.py"],
            self.manifests,
            self.rs_sources,
        )
        self.assertEqual(mixed_crate["suites"], ["tier1-0", "tier1-1"])
        self.assertFalse(mixed_crate["full"])

        mixed_prose = ci_select.select_paths(
            ["README.md", "scripts/ship/tiers.md", "scripts/lint/size.py"],
            self.manifests,
            self.rs_sources,
        )
        self.assertEqual(mixed_prose["suites"], [])
        self.assertFalse(mixed_prose["full"])

    def test_playbook_only_files_select_nothing(self) -> None:
        paths = [
            "playbook.json",
            "fleet-shape.json",
            ".tree-guard.conf",
            "scripts/lint/size.py",
            "scripts/generate/all.sh",
            "config/contracts/optimization-budgets.json",
        ]
        sel = ci_select.select_paths(paths, self.manifests, self.rs_sources)
        self.assertEqual(sel["suites"], [])
        self.assertFalse(sel["full"])

    def test_packing_suite(self) -> None:
        for path in (
            "scripts/packings/energy.py",
            "scripts/packings/test_packings.py",
            "scripts/packings/NOTICE",
            "scripts/__init__.py",
        ):
            plan = ci_select.plan_paths([path], self.manifests, self.rs_sources)
            self.assertEqual(
                plan["checks"],
                [
                    {"name": "playbook", "tier": 1, "always": True},
                    {"name": "packings", "tier": 1, "always": False},
                ],
            )
        paths = ["scripts/packings/proof.py", "scripts/packings/linear.py"]
        mixed = ci_select.select_paths(
            paths + ["crates/solo/src/lib.rs"], self.manifests, self.rs_sources
        )
        self.assertEqual(mixed["packages"], ["solo"])
        self.assertEqual(mixed["suites"], ["packings", "tier1-0", "tier1-1"])
        pinned = ci_select.select_paths(
            paths + ["Cargo.lock"], self.manifests, self.rs_sources
        )
        self.assertTrue(pinned["full"])
        self.assertEqual(pinned["suites"], ["packings", *ci_select.crates.ALL_SUITES])

    def test_scripts_routing(self) -> None:
        fleet = ci_select.select_paths(
            ["scripts/fleet/env_reads.py"], self.manifests, self.rs_sources
        )
        self.assertEqual(fleet["suites"], ["tier1-0", "tier1-1"])
        self.assertFalse(fleet["full"])

        ship = ci_select.select_paths(
            ["scripts/ship/ci_select.py"], self.manifests, self.rs_sources
        )
        self.assertEqual(
            ship["suites"],
            ["tier1-0", "tier1-1", "tier2-0", "tier2-1", "tier3-0", "tier3-1"],
        )
        self.assertFalse(ship["full"])

        smt = ci_select.select_paths(
            ["scripts/smt/z3.pin"], self.manifests, self.rs_sources
        )
        self.assertEqual(
            smt["suites"],
            ["tier1-0", "tier1-1", "tier2-0", "tier2-1", "tier3-0", "tier3-1"],
        )
        self.assertFalse(smt["full"])

        tools_dir = ci_select.select_paths(
            ["config/tools-dir"],
            {
                "crates/recant-smt": '[package]\nname = "recant-smt"\n',
            },
            {
                "crates/recant-smt/tests/s.rs": (
                    '#[test]\n#[ignore = "tier2"]\nfn tier2_s() {}\n'
                    '#[test]\n#[ignore = "needs Z3"]\nfn z_s() {}\n'
                ),
            },
        )
        self.assertEqual(
            tools_dir["suites"],
            ["tier1-0", "tier1-1", "tier2-0", "tier2-1", "tier3-0", "tier3-1"],
        )
        self.assertFalse(tools_dir["full"])

    def test_reverse_dep_closure_and_isolated_crate(self) -> None:
        solo = ci_select.select_paths(
            ["crates/solo/src/lib.rs"], self.manifests, self.rs_sources
        )
        self.assertEqual(solo["suites"], ["tier1-0", "tier1-1"])
        self.assertFalse(solo["full"])

        leaf = ci_select.select_paths(
            ["crates/leaf/src/lib.rs"], self.manifests, self.rs_sources
        )
        self.assertEqual(
            leaf["suites"],
            ["tier1-0", "tier1-1", "tier2-0", "tier2-1", "tier3-0", "tier3-1"],
        )
        self.assertFalse(leaf["full"])

        # Editing crates/mid/Cargo.toml is NOT a root pin (full: false)
        mid_toml = ci_select.select_paths(
            ["crates/mid/Cargo.toml"], self.manifests, self.rs_sources
        )
        self.assertEqual(
            mid_toml["suites"],
            ["tier1-0", "tier1-1", "tier2-0", "tier2-1", "tier3-0", "tier3-1"],
        )
        self.assertFalse(mid_toml["full"])

    def test_bin_path_ignored_and_nested_manifest_propagates_to_parent(self) -> None:
        nested = ci_select.select_paths(
            ["crates/parent/nested/src/main.rs"], self.manifests, self.rs_sources
        )
        self.assertEqual(nested["suites"], ["tier1-0", "tier1-1", "tier2-0", "tier2-1"])
        self.assertFalse(nested["full"])

        rev_deps, dev_rev_deps, _, _ = ci_select.crates.build_graph(
            self.manifests, self.rs_sources
        )
        self.assertIn("crates/parent", rev_deps["crates/parent/nested"])
        self.assertEqual(rev_deps["crates/solo"], set())

    def test_deleted_or_unowned_crate_path_fails_closed(self) -> None:
        for path in ("crates/deleted/src/lib.rs", "crates/orphan.rs"):
            sel = ci_select.select_paths([path], self.manifests, self.rs_sources)
            self.assertEqual(
                sel["suites"],
                ["tier1-0", "tier1-1", "tier2-0", "tier2-1", "tier3-0", "tier3-1"],
                path,
            )
            self.assertFalse(sel["full"], path)

    def test_workspace_dep_fails_closed(self) -> None:
        manifests = dict(self.manifests)
        manifests["crates/solo"] = (
            '[package]\nname = "solo"\n[dependencies]\nserde = { workspace = true }\n'
        )
        sel = ci_select.select_paths(
            ["crates/solo/src/lib.rs"], manifests, self.rs_sources
        )
        self.assertEqual(
            sel["suites"],
            ["tier1-0", "tier1-1", "tier2-0", "tier2-1", "tier3-0", "tier3-1"],
        )
        self.assertFalse(sel["full"])

    def test_unknown_top_level_path_fails_closed(self) -> None:
        sel = ci_select.select_paths(
            ["mystery/data.bin"], self.manifests, self.rs_sources
        )
        self.assertEqual(
            sel["suites"],
            ["tier1-0", "tier1-1", "tier2-0", "tier2-1", "tier3-0", "tier3-1"],
        )
        self.assertFalse(sel["full"])
        self.assertIsNone(sel["packages"])

    def test_scoped_packages_and_meter_budgets_precision(self) -> None:
        solo = ci_select.select_paths(
            ["crates/solo/src/lib.rs"], self.manifests, self.rs_sources
        )
        self.assertEqual(solo["packages"], ["solo"])

        leaf = ci_select.select_paths(
            ["crates/leaf/src/lib.rs"], self.manifests, self.rs_sources
        )
        self.assertEqual(leaf["packages"], ["leaf", "mid", "top"])

        manifests = dict(self.manifests)
        manifests["crates/recant-meter-budgets"] = (
            '[package]\nname = "recant-meter-budgets"\n'
        )
        manifests["crates/recant-spice"] = (
            '[package]\nname = "recant-spice"\n'
            '[dev-dependencies]\nrecant-meter-budgets = { path = "../recant-meter-budgets" }\n'
        )
        manifests["crates/recant-smt"] = (
            '[package]\nname = "recant-smt"\n'
            '[dev-dependencies]\nrecant-meter-budgets = { path = "../recant-meter-budgets" }\n'
        )
        sel = ci_select.select_paths(
            ["crates/recant-meter-budgets/src/spice.rs"],
            manifests,
            self.rs_sources,
        )
        self.assertEqual(sel["suites"], ["tier1-0", "tier1-1"])
        self.assertEqual(sel["packages"], ["recant-meter-budgets", "recant-spice"])
        self.assertNotIn("recant-smt", sel["packages"])

        # Editing lib.rs (TIER_LIMITS) fans out to all dev-dependents.
        sel_lib = ci_select.select_paths(
            ["crates/recant-meter-budgets/src/lib.rs"],
            manifests,
            self.rs_sources,
        )
        self.assertEqual(
            sel_lib["suites"],
            ["tier1-0", "tier1-1", "tier2-0", "tier2-1", "tier3-0", "tier3-1"],
        )
        self.assertIn("recant-smt", sel_lib["packages"])
        self.assertIn("recant-spice", sel_lib["packages"])

    def test_spec_and_tier3_solver_scope_to_seed_closures(self) -> None:
        manifests = dict(self.manifests)
        manifests["crates/recant-engine"] = '[package]\nname = "recant-engine"\n'
        manifests["crates/recant-viz"] = '[package]\nname = "recant-viz"\n'
        manifests["crates/recant-syntax"] = '[package]\nname = "recant-syntax"\n'
        manifests["crates/recant-core-model"] = (
            '[package]\nname = "recant-core-model"\n'
        )
        manifests["crates/recant-layout"] = '[package]\nname = "recant-layout"\n'
        rs = dict(self.rs_sources)
        rs["crates/recant-engine/src/lib.rs"] = "#[test]\nfn e() {}\n"
        rs["crates/recant-viz/src/lib.rs"] = "#[test]\nfn v() {}\n"
        rs["crates/recant-syntax/src/lib.rs"] = "#[test]\nfn sy() {}\n"
        rs["crates/recant-core-model/src/lib.rs"] = "#[test]\nfn cm() {}\n"
        rs["crates/recant-layout/src/lib.rs"] = "#[test]\nfn la() {}\n"

        eng = ci_select.select_paths(
            ["spec/engine/APPS.md", "crates/recant-engine/src/lib.rs"],
            manifests,
            rs,
        )
        self.assertEqual(eng["packages"], ["recant-cli", "recant-engine", "recant-viz"])
        self.assertNotIn("recant-smt", eng["packages"])
        self.assertNotIn("recant-layout", eng["packages"])

        t3 = ci_select.select_paths(
            ["scripts/ship/tier3-solver.sh", "spec/lang/README.md"],
            manifests,
            rs,
        )
        self.assertEqual(
            t3["packages"],
            ["recant-cli", "recant-core-model", "recant-smt", "recant-syntax"],
        )
        self.assertNotIn("recant-layout", t3["packages"])
        self.assertNotIn("recant-spice", t3["packages"])

        # Missing seed manifest must fail closed to packages=None.
        missing = ci_select.select_paths(
            ["scripts/ship/tier3-solver.sh"], self.manifests, self.rs_sources
        )
        self.assertIsNone(missing["packages"])
        self.assertEqual(
            missing["suites"],
            ["tier1-0", "tier1-1", "tier2-0", "tier2-1", "tier3-0", "tier3-1"],
        )

        # Other scripts/ship files still select all packages.
        steps = ci_select.select_paths(["scripts/ship/ship-steps.sh"], manifests, rs)
        self.assertIsNone(steps["packages"])
        self.assertEqual(
            steps["suites"],
            ["tier1-0", "tier1-1", "tier2-0", "tier2-1", "tier3-0", "tier3-1"],
        )

        for path in (
            "spec/apps/grid_phasor.rc",
            "selfhost/decl/67-budx.rc",
        ):
            sel = ci_select.select_paths([path], manifests, rs)
            self.assertFalse(sel["full"], path)
            self.assertEqual(sel["packages"], ["recant-cli"], path)
            self.assertEqual(
                sel["suites"],
                ["tier1-0", "tier1-1", "tier2-0", "tier2-1", "tier3-0", "tier3-1"],
                path,
            )

        for md_path in ("spec/apps/README.md", "selfhost/README.md"):
            alone = ci_select.select_paths([md_path], manifests, rs)
            self.assertFalse(alone["full"], md_path)
            self.assertEqual(alone["suites"], [], md_path)
            self.assertEqual(alone["packages"], [], md_path)
            mixed = ci_select.select_paths(
                [md_path, "scripts/lint/size.py"], manifests, rs
            )
            self.assertFalse(mixed["full"], md_path)
            self.assertEqual(mixed["packages"], ["recant-cli"], md_path)

        no_cli = {k: v for k, v in self.manifests.items() if k != "crates/recant-cli"}
        for path in (
            "spec/apps/grid_phasor.rc",
            "selfhost/decl/67-budx.rc",
            "llms.txt",
        ):
            sel = ci_select.select_paths([path], no_cli, self.rs_sources)
            self.assertIsNone(sel["packages"], path)
            self.assertEqual(
                sel["suites"],
                ["tier1-0", "tier1-1", "tier2-0", "tier2-1", "tier3-0", "tier3-1"],
                path,
            )

        skill_only = ci_select.select_paths(["SKILL.md"], manifests, rs)
        self.assertFalse(skill_only["full"])
        self.assertEqual(skill_only["suites"], [])
        self.assertEqual(skill_only["packages"], [])
        self.assertEqual(skill_only["reason"], "docs only")

        skill_mixed = ci_select.select_paths(
            ["SKILL.md", "scripts/lint/size.py"], manifests, rs
        )
        self.assertFalse(skill_mixed["full"])
        self.assertEqual(skill_mixed["packages"], ["recant-cli"])
        self.assertEqual(skill_mixed["reason"], "SKILL.md")

        llms_only = ci_select.select_paths(["llms.txt"], manifests, rs)
        self.assertFalse(llms_only["full"])
        self.assertEqual(llms_only["packages"], ["recant-cli"])
        self.assertEqual(llms_only["reason"], "llms.txt")


if __name__ == "__main__":
    unittest.main()
