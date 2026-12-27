"""Unit tests for scripts/ship/ci_select.py (#750)."""

from __future__ import annotations

import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import ci_select  # noqa: E402


REPO_ROOT = str(Path(__file__).resolve().parents[2])


class CiSelectPureTests(unittest.TestCase):
    def test_real_syntax_graph_excludes_lifter_and_baseline(self) -> None:
        root = Path(REPO_ROOT)
        manifests = {
            str(p.parent.relative_to(root)): p.read_text()
            for p in (root / "crates").rglob("Cargo.toml")
        }
        sources = {
            str(p.relative_to(root)): p.read_text()
            for p in (root / "crates").rglob("*.rs")
        }
        for changed in ("crates/recant-syntax/src/lib.rs", "spec/lang/grammar.ebnf"):
            with self.subTest(changed=changed):
                selected = ci_select.select_paths([changed], manifests, sources)
                self.assertFalse(selected["full"])
                self.assertIn("recant-syntax", selected["packages"])
                self.assertIn("recant-mir", selected["packages"])
                self.assertNotIn("recant-lift", selected["packages"])
                self.assertNotIn("recant-baseline", selected["packages"])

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
            '[package]\nname = "consumer"\n'
            '[dependencies]\ntop = { path = "../top" }\n'
        )
        self.manifests["crates/dev-consumer"] = (
            '[package]\nname = "dev-consumer"\n'
            '[dev-dependencies]\ntop = { path = "../top" }\n'
        )
        result = ci_select.select_paths(["crates/mid/src/lib.rs"], self.manifests, self.rs_sources)
        self.assertEqual(result["packages"], ["mid", "top"])
        result = ci_select.select_paths(["crates/leaf/src/lib.rs"], self.manifests, self.rs_sources)
        self.assertEqual(result["packages"], ["leaf", "mid", "top"])

    def test_empty_diff_selects_nothing(self) -> None:
        sel = ci_select.select_paths([], self.manifests, self.rs_sources)
        self.assertEqual(sel["suites"], [])
        self.assertFalse(sel["full"])

    def test_root_pins_trigger_full(self) -> None:
        for pin in ("Cargo.toml", "Cargo.lock", "rust-toolchain.toml", ".cargo/config.toml"):
            sel = ci_select.select_paths([pin], self.manifests, self.rs_sources)
            self.assertTrue(sel["full"], pin)
            self.assertEqual(sel["suites"], ["tier1-0", "tier1-1", "tier2-0", "tier2-1", "tier3-0", "tier3-1"], pin)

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
        self.assertEqual(mixed_spec["suites"], ["tier1-0", "tier1-1", "tier2-0", "tier2-1", "tier3-0", "tier3-1"])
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

    def test_scripts_routing(self) -> None:
        fleet = ci_select.select_paths(
            ["scripts/fleet/env_reads.py"], self.manifests, self.rs_sources
        )
        self.assertEqual(fleet["suites"], ["tier1-0", "tier1-1"])
        self.assertFalse(fleet["full"])

        ship = ci_select.select_paths(
            ["scripts/ship/ci_select.py"], self.manifests, self.rs_sources
        )
        self.assertEqual(ship["suites"], ["tier1-0", "tier1-1", "tier2-0", "tier2-1", "tier3-0", "tier3-1"])
        self.assertFalse(ship["full"])

        smt = ci_select.select_paths(
            ["scripts/smt/z3.pin"], self.manifests, self.rs_sources
        )
        self.assertEqual(smt["suites"], ["tier1-0", "tier1-1", "tier2-0", "tier2-1", "tier3-0", "tier3-1"])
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
        self.assertEqual(tools_dir["suites"], ["tier1-0", "tier1-1", "tier2-0", "tier2-1", "tier3-0", "tier3-1"])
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
        self.assertEqual(leaf["suites"], ["tier1-0", "tier1-1", "tier2-0", "tier2-1", "tier3-0", "tier3-1"])
        self.assertFalse(leaf["full"])

        # Editing crates/mid/Cargo.toml is NOT a root pin (full: false)
        mid_toml = ci_select.select_paths(
            ["crates/mid/Cargo.toml"], self.manifests, self.rs_sources
        )
        self.assertEqual(mid_toml["suites"], ["tier1-0", "tier1-1", "tier2-0", "tier2-1", "tier3-0", "tier3-1"])
        self.assertFalse(mid_toml["full"])

    def test_bin_path_ignored_and_nested_manifest_propagates_to_parent(self) -> None:
        nested = ci_select.select_paths(
            ["crates/parent/nested/src/main.rs"], self.manifests, self.rs_sources
        )
        self.assertEqual(nested["suites"], ["tier1-0", "tier1-1", "tier2-0", "tier2-1"])
        self.assertFalse(nested["full"])

        rev_deps, dev_rev_deps, _, _ = ci_select.build_graph(self.manifests, self.rs_sources)
        self.assertIn("crates/parent", rev_deps["crates/parent/nested"])
        self.assertEqual(rev_deps["crates/solo"], set())

    def test_deleted_or_unowned_crate_path_fails_closed(self) -> None:
        for path in ("crates/deleted/src/lib.rs", "crates/orphan.rs"):
            sel = ci_select.select_paths([path], self.manifests, self.rs_sources)
            self.assertEqual(sel["suites"], ["tier1-0", "tier1-1", "tier2-0", "tier2-1", "tier3-0", "tier3-1"], path)
            self.assertFalse(sel["full"], path)

    def test_workspace_dep_fails_closed(self) -> None:
        manifests = dict(self.manifests)
        manifests["crates/solo"] = (
            '[package]\nname = "solo"\n[dependencies]\nserde = { workspace = true }\n'
        )
        sel = ci_select.select_paths(
            ["crates/solo/src/lib.rs"], manifests, self.rs_sources
        )
        self.assertEqual(sel["suites"], ["tier1-0", "tier1-1", "tier2-0", "tier2-1", "tier3-0", "tier3-1"])
        self.assertFalse(sel["full"])

    def test_unknown_top_level_path_fails_closed(self) -> None:
        sel = ci_select.select_paths(["mystery/data.bin"], self.manifests, self.rs_sources)
        self.assertEqual(sel["suites"], ["tier1-0", "tier1-1", "tier2-0", "tier2-1", "tier3-0", "tier3-1"])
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
        self.assertEqual(sel_lib["suites"], ["tier1-0", "tier1-1", "tier2-0", "tier2-1", "tier3-0", "tier3-1"])
        self.assertIn("recant-smt", sel_lib["packages"])
        self.assertIn("recant-spice", sel_lib["packages"])

    def test_spec_and_tier3_solver_scope_to_seed_closures(self) -> None:
        manifests = dict(self.manifests)
        manifests["crates/recant-engine"] = '[package]\nname = "recant-engine"\n'
        manifests["crates/recant-viz"] = '[package]\nname = "recant-viz"\n'
        manifests["crates/recant-syntax"] = '[package]\nname = "recant-syntax"\n'
        manifests["crates/recant-core-model"] = '[package]\nname = "recant-core-model"\n'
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
        self.assertEqual(missing["suites"], ["tier1-0", "tier1-1", "tier2-0", "tier2-1", "tier3-0", "tier3-1"])

        # Other scripts/ship files still select all packages.
        steps = ci_select.select_paths(["scripts/ship/ship-steps.sh"], manifests, rs)
        self.assertIsNone(steps["packages"])
        self.assertEqual(steps["suites"], ["tier1-0", "tier1-1", "tier2-0", "tier2-1", "tier3-0", "tier3-1"])

        for path in (
            "spec/apps/grid_phasor.rc",
            "selfhost/decl/67-budx.rc",
        ):
            sel = ci_select.select_paths([path], manifests, rs)
            self.assertFalse(sel["full"], path)
            self.assertEqual(sel["packages"], ["recant-cli"], path)
            self.assertEqual(sel["suites"], ["tier1-0", "tier1-1", "tier2-0", "tier2-1", "tier3-0", "tier3-1"], path)

        for md_path in ("spec/apps/README.md", "selfhost/README.md"):
            alone = ci_select.select_paths([md_path], manifests, rs)
            self.assertFalse(alone["full"], md_path)
            self.assertEqual(alone["suites"], [], md_path)
            self.assertEqual(alone["packages"], [], md_path)
            mixed = ci_select.select_paths([md_path, "scripts/lint/size.py"], manifests, rs)
            self.assertFalse(mixed["full"], md_path)
            self.assertEqual(mixed["packages"], ["recant-cli"], md_path)

        no_cli = {k: v for k, v in self.manifests.items() if k != "crates/recant-cli"}
        for path in ("spec/apps/grid_phasor.rc", "selfhost/decl/67-budx.rc", "llms.txt"):
            sel = ci_select.select_paths([path], no_cli, self.rs_sources)
            self.assertIsNone(sel["packages"], path)
            self.assertEqual(sel["suites"], ["tier1-0", "tier1-1", "tier2-0", "tier2-1", "tier3-0", "tier3-1"], path)

        skill_only = ci_select.select_paths(["SKILL.md"], manifests, rs)
        self.assertFalse(skill_only["full"])
        self.assertEqual(skill_only["suites"], [])
        self.assertEqual(skill_only["packages"], [])
        self.assertEqual(skill_only["reason"], "docs only")

        skill_mixed = ci_select.select_paths(["SKILL.md", "scripts/lint/size.py"], manifests, rs)
        self.assertFalse(skill_mixed["full"])
        self.assertEqual(skill_mixed["packages"], ["recant-cli"])
        self.assertEqual(skill_mixed["reason"], "SKILL.md")

        llms_only = ci_select.select_paths(["llms.txt"], manifests, rs)
        self.assertFalse(llms_only["full"])
        self.assertEqual(llms_only["packages"], ["recant-cli"])
        self.assertEqual(llms_only["reason"], "llms.txt")


class CiSelectRepoTests(unittest.TestCase):
    def test_self_diff_against_head_is_empty(self) -> None:
        sel = ci_select.select_from_repo(REPO_ROOT, "HEAD")
        self.assertEqual(sel["suites"], [])
        self.assertFalse(sel["full"])

    def test_cli_prints_single_valid_json_line_and_ignores_dirty_files(self) -> None:
        with tempfile.TemporaryDirectory() as td:
            def git(*args: str) -> None:
                subprocess.run(
                    ["git", "-C", td, *args],
                    check=True,
                    stdout=subprocess.PIPE,
                    stderr=subprocess.PIPE,
                )

            git("init", "-q")
            git("config", "user.email", "test@example.com")
            git("config", "user.name", "Test")
            crate_dir = Path(td) / "crates" / "demo" / "src"
            crate_dir.mkdir(parents=True)
            (Path(td) / "crates" / "demo" / "Cargo.toml").write_text(
                '[package]\nname = "demo"\n', encoding="utf-8"
            )
            (crate_dir / "lib.rs").write_text("#[test]\nfn a() {}\n", encoding="utf-8")
            (Path(td) / "README.md").write_text("# Demo\n", encoding="utf-8")
            git("add", ".")
            git("commit", "-q", "-m", "init")
            base_sha = subprocess.check_output(
                ["git", "-C", td, "rev-parse", "HEAD"], text=True
            ).strip()

            # Uncommitted changes must NOT pollute a HEAD..HEAD selection.
            (Path(td) / "Cargo.toml").write_text("[workspace]\n", encoding="utf-8")
            (crate_dir / "lib.rs").write_text("#[test]\nfn b() {}\n", encoding="utf-8")

            env = dict(os.environ)
            env["PLAYBOOK_BASE"] = base_sha
            proc = subprocess.run(
                [sys.executable, str(Path(__file__).resolve().parent / "ci_select.py"), "--root", td],
                env=env,
                check=True,
                text=True,
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
            )
            lines = proc.stdout.strip().splitlines()
            self.assertEqual(len(lines), 1)
            sel = json.loads(lines[0])
            self.assertEqual(sel["suites"], [])
            self.assertFalse(sel["full"])

            # Commit crate edit and verify committed selection picks tier1 only.
            git("add", "crates/demo/src/lib.rs")
            git("commit", "-q", "-m", "edit demo")
            sel2 = ci_select.select_from_repo(td, base_sha)
            self.assertEqual(sel2["suites"], ["tier1-0", "tier1-1"])
            self.assertFalse(sel2["full"])

    def test_spec_and_tier3_seeds_cover_every_repo_reader(self) -> None:
        import posixpath
        import re

        root = Path(REPO_ROOT)
        tree_raw = ci_select._git(REPO_ROOT, ["ls-tree", "-r", "-z", "--name-only", "HEAD", "crates"])
        tracked = [x.decode("utf-8", errors="replace") for x in tree_raw.split(b"\0") if x]
        manifest_paths = [p for p in tracked if posixpath.basename(p) == "Cargo.toml"]
        rs_paths = [p for p in tracked if p.endswith(".rs")]
        blobs = ci_select._read_head_files(REPO_ROOT, manifest_paths + rs_paths)
        manifests = {posixpath.dirname(p): blobs[p] for p in manifest_paths}
        rs_sources = {p: blobs[p] for p in rs_paths}
        rev_deps, dev_rev_deps, _, _ = ci_select.build_graph(manifests, rs_sources)
        manifest_dirs = set(manifests)

        # Every `-p <pkg>` invoked by tier3-solver.sh must be in TIER3_SOLVER_SEEDS.
        t3_text = (root / "scripts/ship/tier3-solver.sh").read_text(encoding="utf-8")
        t3_pkgs = set(re.findall(r"\brun_tier3\b[^\n]*?-p\s+([a-z0-9_-]+)", t3_text))
        t3_seed_pkgs = {
            ci_select._package_name(manifests[d], d)
            for d in ci_select.TIER3_SOLVER_SEEDS
        }
        self.assertTrue(t3_pkgs.issubset(t3_seed_pkgs), f"missing tier3 seeds: {t3_pkgs - t3_seed_pkgs}")

        # Every Rust file with a non-comment reference to spec/<area>/ or selfhost
        # must lie in the reverse-dependency closure of its seed crates.
        seed_checks = [
            (prefix, seeds, re.compile(re.escape(prefix)))
            for prefix, seeds in ci_select.SPEC_SEEDS.items()
        ] + [
            ("selfhost/", ci_select.SELFHOST_SEEDS, re.compile(r'"selfhost(?:/|")|selfhost/'))
        ]
        for label, seeds, pattern in seed_checks:
            covered = ci_select._closure_dirs(list(seeds), rev_deps, dev_rev_deps)
            for path, text in rs_sources.items():
                owner = ci_select._longest_manifest(path, manifest_dirs)
                if owner is None or owner in covered:
                    continue
                for line in text.splitlines():
                    stripped = line.lstrip()
                    if stripped.startswith("//"):
                        continue
                    if pattern.search(stripped):
                        self.fail(f"{path} references {label!r} outside {seeds!r} closure")

    def test_real_repo_test_only_isolation_and_hub_narrowing(self) -> None:
        root = Path(REPO_ROOT)
        manifests = {
            str(p.parent.relative_to(root)): p.read_text(encoding="utf-8")
            for p in (root / "crates").rglob("Cargo.toml")
        }
        rs_sources = {
            str(p.relative_to(root)): p.read_text(encoding="utf-8")
            for p in (root / "crates").rglob("*.rs")
        }
        pre = ci_select.prepare_graph(manifests, rs_sources)

        # Test-only edit in a core crate must NOT fan out to reverse dependents.
        mir_test = ci_select.select_paths(["crates/recant-mir/tests/borrows.rs"], manifests, rs_sources, precomputed=pre)
        self.assertEqual(mir_test["packages"], ["recant-mir"])
        self.assertEqual(mir_test["suites"], ["tier1-0", "tier1-1"])
        self.assertEqual(mir_test.get("targets"), {"recant-mir": ["borrows"]})

        # Cross-crate #[path] edit in recant-engine/src/arx256.rs still triggers recant-smt::certs_backend.
        arx = ci_select.select_paths(["crates/recant-engine/src/arx256.rs"], manifests, rs_sources, precomputed=pre)
        self.assertIn("recant-smt", arx["packages"])
        self.assertIn("certs_backend", (arx.get("targets") or {}).get("recant-smt", []))

        # Hub narrowing drops Tier 3 Z3 for recant-onnx, recant-fmt, and recant-engine.
        for path, forbidden_suite in (
            ("crates/recant-onnx/src/lib.rs", "tier3-0"),
            ("crates/recant-fmt/src/lib.rs", "tier3-0"),
            ("crates/recant-engine/src/lib.rs", "tier3-0"),
            ("scripts/fleet/env_reads.py", "tier2-0"),
        ):
            sel = ci_select.select_paths([path], manifests, rs_sources, precomputed=pre)
            self.assertNotIn(forbidden_suite, sel["suites"], f"{path}: {sel}")

        # recant-cgen and recant-netlist narrow recant-smt to certs_cgen_netlist only.
        for path in ("crates/recant-cgen/src/lib.rs", "crates/recant-netlist/src/lib.rs"):
            sel = ci_select.select_paths([path], manifests, rs_sources, precomputed=pre)
            self.assertEqual(
                (sel.get("targets") or {}).get("recant-smt"),
                ["certs_cgen_netlist", "recant_smt"],
                f"{path}: {sel}",
            )

        # Static soundness audit: every `recant-smt` test target importing a narrowed crate
        # must appear in HUB_NARROWING.
        import ci_select_graph

        for src_crate, hub_map in ci_select_graph.HUB_NARROWING.items():
            rust_dep = src_crate.removeprefix("crates/").split("/")[0].replace("-", "_")
            for hub_dir, allowed_targets in hub_map.items():
                hub_pkg = ci_select._package_name(manifests[hub_dir], hub_dir)
                for path, text in rs_sources.items():
                    if not path.startswith(hub_dir + "/tests/"):
                        continue
                    tgt = ci_select_graph.target_of_rs(path, hub_dir, hub_pkg)
                    if tgt is None or tgt in allowed_targets:
                        continue
                    for line in text.splitlines():
                        code = line.lstrip()
                        if code.startswith("//"):
                            continue
                        if f"{rust_dep}::" in code or f"use {rust_dep};" in code:
                            self.fail(
                                f"{path} directly imports {rust_dep}, but HUB_NARROWING[{src_crate!r}][{hub_dir!r}] "
                                f"omits target {tgt!r}"
                            )

        # Every declared probe in playbook.json must pass against plan_paths on the real tree.
        pb = json.loads((root / "playbook.json").read_text(encoding="utf-8"))
        self.assertTrue(pb["ci"].get("adaptive"))
        for probe in pb["ci"].get("probes", []):
            plan = ci_select.plan_paths(probe["files"], manifests, rs_sources, precomputed=pre)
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
