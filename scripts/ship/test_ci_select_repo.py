import json
import os
import subprocess
import sys
import tempfile
import unittest
from importlib import import_module
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
ci_select = import_module("ci_select")
REPO_ROOT = str(Path(__file__).resolve().parents[2])


class CiSelectRepoTests(unittest.TestCase):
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
        pre = ci_select.prepare_graph(manifests, sources)
        for changed in ("crates/recant-syntax/src/lib.rs", "spec/lang/grammar.ebnf"):
            with self.subTest(changed=changed):
                selected = ci_select.select_paths(
                    [changed], manifests, sources, precomputed=pre
                )
                self.assertFalse(selected["full"])
                self.assertIn("recant-syntax", selected["packages"])
                self.assertIn("recant-mir", selected["packages"])
                self.assertNotIn("recant-lift", selected["packages"])
                self.assertNotIn("recant-baseline", selected["packages"])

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

            (Path(td) / "Cargo.toml").write_text("[workspace]\n", encoding="utf-8")
            (crate_dir / "lib.rs").write_text("#[test]\nfn b() {}\n", encoding="utf-8")

            env = dict(os.environ)
            env["PLAYBOOK_BASE"] = base_sha
            proc = subprocess.run(
                [
                    sys.executable,
                    str(Path(__file__).resolve().parent / "ci_select.py"),
                    "--root",
                    td,
                ],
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

            git("add", "crates/demo/src/lib.rs")
            git("commit", "-q", "-m", "edit demo")
            sel2 = ci_select.select_from_repo(td, base_sha)
            self.assertEqual(sel2["suites"], ["tier1-0", "tier1-1"])
            self.assertFalse(sel2["full"])

    def test_spec_and_tier3_seeds_cover_every_repo_reader(self) -> None:
        import re

        root = Path(REPO_ROOT)
        manifests, rs_sources = ci_select._load_head_tree(REPO_ROOT)
        rev_deps, dev_rev_deps, _, _ = ci_select.crates.build_graph(
            manifests, rs_sources
        )
        manifest_dirs = set(manifests)

        t3_text = (root / "scripts/ship/tier3-solver.sh").read_text(encoding="utf-8")
        t3_pkgs = set(re.findall(r"\brun_tier3\b[^\n]*?-p\s+([a-z0-9_-]+)", t3_text))
        t3_seed_pkgs = {
            ci_select.package_name(manifests[d], d)
            for d in ci_select.crates.TIER3_SOLVER_SEEDS
        }
        self.assertTrue(
            t3_pkgs.issubset(t3_seed_pkgs),
            f"missing tier3 seeds: {t3_pkgs - t3_seed_pkgs}",
        )

        seed_checks = [
            (prefix, seeds, re.compile(re.escape(prefix)))
            for prefix, seeds in ci_select.crates.SPEC_SEEDS.items()
        ] + [
            (
                "selfhost/",
                ci_select.crates.SELFHOST_SEEDS,
                re.compile(r'"selfhost(?:/|")|selfhost/'),
            )
        ]
        for label, seeds, pattern in seed_checks:
            covered = ci_select.crates.closure_dirs(list(seeds), rev_deps, dev_rev_deps)
            for path, text in rs_sources.items():
                owner = ci_select.longest_manifest(path, manifest_dirs)
                if owner is None or owner in covered:
                    continue
                for line in text.splitlines():
                    stripped = line.lstrip()
                    if stripped.startswith("//"):
                        continue
                    if pattern.search(stripped):
                        self.fail(
                            f"{path} references {label!r} outside {seeds!r} closure"
                        )


if __name__ == "__main__":
    unittest.main()
