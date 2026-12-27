"""Unit tests for single-pass Cargo build planning (`par_build.py`) (#2653)."""

from __future__ import annotations

import importlib.util
import io
import json
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))
import par_build  # noqa: E402
import par_plan  # noqa: E402

_PAR_TEST_PATH = Path(__file__).resolve().parent / "par-test.py"
_SPEC = importlib.util.spec_from_file_location("par_test_build", _PAR_TEST_PATH)
par_test = importlib.util.module_from_spec(_SPEC)
assert _SPEC and _SPEC.loader
_SPEC.loader.exec_module(par_test)

TESTED_BINS = frozenset({("recant-baseline-firmware", "workloads")})
INV_PKG = "recant-meter-budgets"
INV_TGT = "invariants"


def _sample_meta() -> dict[str, par_build.PkgTargets]:
    return {
        "recant-netlist": par_build.PkgTargets(
            "recant_netlist",
            frozenset({"adiabatic", "control_flow"}),
            frozenset(),
            all_tests=frozenset({"adiabatic", "control_flow", "kernels"}),
        ),
        "recant-lawgen": par_build.PkgTargets(
            "recant_lawgen",
            frozenset({"kernels", "lawgen"}),
            frozenset(),
        ),
        "recant-core-model": par_build.PkgTargets("recant_core_model", frozenset({"model"}), frozenset()),
        "recant-cli": par_build.PkgTargets(
            "recant_cli",
            frozenset({"cli", "cli_fmt", "cli_netlist_onnx", "cli_selfhost", "cli_prove"}),
            frozenset({"recant"}),
        ),
        "recant-smt": par_build.PkgTargets(
            "recant_smt",
            frozenset({"certs", "certs_cgen_netlist", "extended_arithmetic"}),
            frozenset(),
        ),
        "recant-mir": par_build.PkgTargets(
            "recant_mir",
            frozenset({"borrows", "extended_arithmetic", "mir"}),
            frozenset(),
        ),
        "recant-backend": par_build.PkgTargets(
            "recant_backend",
            frozenset({"backend", "borrows"}),
            frozenset(),
        ),
        "recant-workloads": par_build.PkgTargets("recant_workloads", frozenset({"workloads"}), frozenset()),
        "recant-baseline-firmware": par_build.PkgTargets(None, frozenset(), frozenset({"workloads"})),
        "recant-meter-budgets": par_build.PkgTargets("recant_meter_budgets", frozenset({"invariants"}), frozenset()),
    }


class ParBuildTests(unittest.TestCase):
    def test_merges_narrowed_hub_and_invariants_into_single_cargo_pass(self) -> None:
        meta = _sample_meta()
        specs = par_build.plan_scoped_builds(
            ["recant-cli", "recant-core-model", "recant-netlist", "recant-smt"],
            {
                "recant-cli": ["recant_cli", "cli", "cli_netlist_onnx"],
                "recant-smt": ["recant_smt", "certs_cgen_netlist"],
            },
            TESTED_BINS,
            INV_PKG,
            INV_TGT,
            meta_loader=lambda: meta,
        )
        self.assertEqual(len(specs), 1, specs)
        cmd = specs[0].cmd
        for pkg in ("recant-cli", "recant-core-model", "recant-meter-budgets", "recant-netlist", "recant-smt"):
            self.assertIn(pkg, cmd)
        self.assertIn("--lib", cmd)
        for tgt in ("adiabatic", "control_flow", "model", "cli", "cli_netlist_onnx", "certs_cgen_netlist", "invariants"):
            self.assertIn(tgt, cmd)
        for excluded in ("certs", "cli_selfhost", "cli_fmt", "cli_prove", "extended_arithmetic"):
            self.assertNotIn(excluded, cmd)
        self.assertEqual(specs[0].invariants_only_key, (INV_PKG, "test", INV_TGT))

        # Filtering drops piggybacked recant-meter-budgets::lib and tags invariants_only.
        built = [
            {"label": "recant-meter-budgets::recant_meter_budgets", "pkg": INV_PKG, "target": "recant_meter_budgets", "kind": ["lib"], "exe": "/a", "cwd": "/a"},
            {"label": "recant-meter-budgets::invariants", "pkg": INV_PKG, "target": INV_TGT, "kind": ["test"], "exe": "/b", "cwd": "/a"},
            {"label": "recant-smt::certs_cgen_netlist", "pkg": "recant-smt", "target": "certs_cgen_netlist", "kind": ["test"], "exe": "/c", "cwd": "/c"},
        ]
        filtered = par_build.filter_artifacts(built, specs[0].allowed_keys, specs[0].invariants_only_key)
        self.assertEqual([b["label"] for b in filtered], ["recant-meter-budgets::invariants", "recant-smt::certs_cgen_netlist"])
        self.assertTrue(filtered[0].get("invariants_only"))
        self.assertFalse(filtered[1].get("invariants_only"))

    def test_splits_packages_only_when_target_names_actually_collide(self) -> None:
        meta = _sample_meta()
        # recant-mir wants ONLY borrows; recant-backend wants ONLY backend (NOT borrows!).
        # Merging them with --test borrows would compile recant-backend::borrows unnecessarily.
        specs = par_build.plan_scoped_builds(
            ["recant-mir", "recant-backend"],
            {"recant-mir": ["borrows"], "recant-backend": ["backend"]},
            TESTED_BINS,
            INV_PKG,
            INV_TGT,
            meta_loader=lambda: meta,
        )
        self.assertEqual(len(specs), 2, specs)
        for spec in specs:
            self.assertNotIn("--lib", spec.cmd)

        # Conversely, a single test-only edit merges with invariants in 1 pass without --lib.
        mir_only = par_build.plan_scoped_builds(
            ["recant-mir"],
            {"recant-mir": ["borrows"]},
            TESTED_BINS,
            INV_PKG,
            INV_TGT,
            meta_loader=lambda: meta,
        )
        self.assertEqual(len(mir_only), 1, mir_only)
        self.assertNotIn("--lib", mir_only[0].cmd)
        self.assertIn("borrows", mir_only[0].cmd)
        self.assertIn("invariants", mir_only[0].cmd)

    def test_bin_and_test_distinction_and_invariants_priority(self) -> None:
        meta = _sample_meta()
        fw = par_build.plan_scoped_builds(
            ["recant-baseline-firmware"],
            {"recant-baseline-firmware": ["workloads"]},
            TESTED_BINS,
            INV_PKG,
            INV_TGT,
            meta_loader=lambda: meta,
        )
        self.assertEqual(len(fw), 1, fw)
        self.assertIn("--bin", fw[0].cmd)
        self.assertNotIn("--lib", fw[0].cmd)
        self.assertIn("invariants", fw[0].cmd)

        # Unknown narrowed target must fail closed to per-package fallback so Cargo rejects it.
        bad = par_build.plan_scoped_builds(
            ["recant-cli"],
            {"recant-cli": ["nonexistent_target"]},
            TESTED_BINS,
            INV_PKG,
            INV_TGT,
            meta_loader=lambda: meta,
        )
        self.assertEqual(len(bad), 2, bad)
        self.assertIn("nonexistent_target", bad[0].cmd)

        # required-features target-name collision (`recant-lawgen::kernels` vs
        # opt-in `recant-netlist::kernels`) must split into separate Cargo passes.
        gated = par_build.plan_scoped_builds(
            ["recant-lawgen", "recant-netlist"],
            None,
            TESTED_BINS,
            INV_PKG,
            INV_TGT,
            meta_loader=lambda: meta,
        )
        self.assertEqual(len(gated), 2, gated)
        for spec in gated:
            self.assertFalse("recant-lawgen" in spec.cmd and "recant-netlist" in spec.cmd, spec.cmd)

        # Verify against real workspace cargo metadata as well.
        real_gated = par_build.plan_scoped_builds(
            ["recant-lawgen", "recant-netlist"],
            None,
            TESTED_BINS,
            INV_PKG,
            INV_TGT,
            meta_loader=par_build.load_workspace_targets,
        )
        self.assertGreaterEqual(len(real_gated), 2, real_gated)
        for spec in real_gated:
            self.assertFalse("recant-lawgen" in spec.cmd and "recant-netlist" in spec.cmd, spec.cmd)

        # test=false lib on invariant_pkg must not piggyback on a group's --lib flag.
        disabled_meta = dict(meta)
        disabled_meta[INV_PKG] = par_build.PkgTargets(
            None, frozenset({INV_TGT}), frozenset(), any_lib=True
        )
        dis_specs = par_build.plan_scoped_builds(
            ["recant-core-model"],
            None,
            TESTED_BINS,
            INV_PKG,
            INV_TGT,
            meta_loader=lambda: disabled_meta,
        )
        self.assertEqual(len(dis_specs), 2, dis_specs)

        # Tier 3 passes `--ignored --skip ::tier2_`; infer_tier must classify it as tier3, not tier2.
        import test_weights
        self.assertEqual(test_weights.infer_tier([]), "tier1")
        self.assertEqual(test_weights.infer_tier(["--ignored", "tier2_"]), "tier2")
        self.assertEqual(test_weights.infer_tier(["--ignored", "--skip", "::tier2_", "--skip", "::audit_"]), "tier3")
        self.assertEqual(test_weights.infer_tier(["--ignored", "--skip=::tier2_"]), "tier3")
        self.assertEqual(test_weights.infer_tier(["--ignored", "--logfile", "/tmp/tier2_.log"]), "tier3")
        self.assertEqual(test_weights.infer_tier(["--ignored", "--report-time", "tier2_"]), "tier2")

        # Invariants start first (including when explicitly selected) and cli_selfhost stays unchunked.
        self.assertEqual(par_plan.PRIORITY["recant-meter-budgets::invariants"], 0)
        self.assertEqual(par_plan.chunk_count("recant-cli::cli_selfhost", 4, total_weight=80.0, test_count=6), 1)
        self.assertEqual(par_plan.chunk_count("recant-meter-budgets::invariants", 4, total_weight=80.0, test_count=13), 1)
        items = par_plan.build_work_items(
            [
                {"label": "recant-smt::certs", "pkg": "recant-smt", "target": "certs", "exe": "/x/c", "cwd": "/x"},
                {"label": "recant-meter-budgets::invariants", "pkg": INV_PKG, "target": INV_TGT, "exe": "/x/i", "cwd": "/x"},
            ],
            [],
            [],
            None,
            2,
            2,
            True,
            None,
            None,
            f"{INV_PKG}::{INV_TGT}",
        )
        self.assertEqual(items[0][2], f"{INV_PKG}::{INV_TGT}")
        self.assertGreaterEqual(items[0][0], 200.0)

    def test_discover_binaries_fallback_and_artifact_filtering(self) -> None:
        recorded: list[list[str]] = []

        def fake_compile(cmd: list[str]) -> list[dict[str, object]]:
            recorded.append(list(cmd))
            if "--test" in cmd and "invariants" in cmd:
                return [{"label": "recant-meter-budgets::invariants", "pkg": "recant-meter-budgets", "target": "invariants", "kind": ["test"], "exe": "/x/inv", "cwd": "/x"}]
            return []

        with mock.patch.object(par_test, "_compile_test_artifacts", side_effect=fake_compile), \
                mock.patch.object(par_test, "load_workspace_targets", return_value=None):
            par_test.discover_binaries(None)
            par_test.discover_binaries(["recant-cli"], {"recant-cli": ["recant_cli", "cli_fmt"]})
            par_test.discover_binaries(["recant-workloads"], {"recant-workloads": ["workloads"]})
            par_test.discover_binaries(["recant-baseline-firmware"], {"recant-baseline-firmware": ["workloads"]})

        self.assertEqual(len(recorded), 7)
        ws_cmd, narrow_cmd, inv_cmd = recorded[:3]
        self.assertIn("--workspace", ws_cmd)
        self.assertIn("--tests", ws_cmd)
        self.assertIn("recant-cli", narrow_cmd)
        self.assertIn("--lib", narrow_cmd)
        self.assertIn("cli_fmt", narrow_cmd)
        self.assertNotIn("--tests", narrow_cmd)
        self.assertIn("invariants", inv_cmd)
        wl_cmd = next(c for c in recorded if "recant-workloads" in c)
        self.assertIn("--test", wl_cmd)
        self.assertNotIn("--bin", wl_cmd)
        fw_cmd = next(c for c in recorded if "recant-baseline-firmware" in c)
        self.assertIn("--bin", fw_cmd)
        self.assertNotIn("--test", fw_cmd)

        ign = {"q16_round_div::z3_ignored"}
        wcmds = par_test.shard_weighted_commands(
            ["q16_round_div::z3_ignored", "fast::unit_a"],
            [],
            2,
            chunks=2,
            label="recant-smt::certs",
            ignored=ign,
        )
        weights_by_test = {cmd[-1]: w for w, cmd in wcmds}
        self.assertEqual(weights_by_test["q16_round_div::z3_ignored"], 0.0)
        self.assertGreater(weights_by_test["fast::unit_a"], 0.0)

        with tempfile.TemporaryDirectory() as td:
            pkg_dir = Path(td) / "demo"
            pkg_dir.mkdir()
            manifest = pkg_dir / "Cargo.toml"
            manifest.write_text('[package]\nname = "demo-pkg"\n', encoding="utf-8")
            events = [
                {"reason": "compiler-artifact", "executable": "/x/lib", "profile": {"test": True}, "target": {"name": "demo_lib", "kind": ["lib"]}, "manifest_path": str(manifest)},
                {"reason": "compiler-artifact", "executable": "/x/it", "profile": {"test": True}, "target": {"name": "it", "kind": ["test"]}, "manifest_path": str(manifest)},
                {"reason": "compiler-artifact", "executable": "/x/wl", "profile": {"test": True}, "target": {"name": "workloads", "kind": ["bin"]}, "manifest_path": str(manifest)},
                {"reason": "compiler-artifact", "executable": "/x/skipbin", "profile": {"test": True}, "target": {"name": "other_bin", "kind": ["bin"]}, "manifest_path": str(manifest)},
                {"reason": "compiler-artifact", "executable": "/x/nontest", "profile": {"test": False}, "target": {"name": "workloads", "kind": ["bin"]}, "manifest_path": str(manifest)},
            ]
            fake_proc = mock.Mock(
                stdout=io.StringIO("\n".join(json.dumps(e) for e in events) + "\n"),
                stderr=io.StringIO(""),
            )
            fake_proc.wait.return_value = 0
            with mock.patch.object(par_test.subprocess, "Popen", return_value=fake_proc):
                bins = par_test._compile_test_artifacts(["cargo", "test"])
        self.assertEqual([b["label"] for b in bins], ["demo-pkg::demo_lib", "demo-pkg::it", "demo-pkg::workloads"])


if __name__ == "__main__":
    unittest.main()
