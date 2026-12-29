from __future__ import annotations

import json
import math
import os
import unittest

from scripts.em3d.coil_catalog import (
    CORES,
    LITZ_AWG_MM,
    MATERIALS,
    copper_sigma_s_per_m,
)
from scripts.em3d.coil_fem import CoilDesign, check_rm_window_fit, solve_rm_coil
from scripts.em3d.coil_validate import solve_coil_fem, validate_coil_datasheets
from scripts.em3d.export_v1 import PDE_CP_PROVENANCES, REQUIRED_FIELDS, SCHEMA_VERSION
from scripts.em3d.host_guard import check_host_load, safe_worker_count
from scripts.em3d.htree_3d_em import analyze_htree_shielding
from scripts.em3d.interposer_em import (
    InterposerCoilDesign,
    compare_glass_vs_silicon,
    solve_interposer_coil,
    verify_rf_mesh_convergence,
)
from scripts.em3d.thermal_3d_fem import StackThermalDesign, solve_stack_thermal_fem
from scripts.em3d.thermal_validate import validate_thermal_vs_1d_lumped


class Engine2PhysicsTests(unittest.TestCase):
    def test_host_guard_and_catalog_physics(self) -> None:
        tel = check_host_load(sibling_active=True)
        self.assertGreaterEqual(tel.nproc, 1)
        self.assertGreater(tel.mem_total_gb, 1.0)
        self.assertGreaterEqual(safe_worker_count(tel.nproc, tel.load_1m), 1)
        self.assertAlmostEqual(copper_sigma_s_per_m(20.0), 5.80e7, delta=1.0e4)
        self.assertLess(copper_sigma_s_per_m(25.0), 5.72e7)
        self.assertEqual(CORES["RM6I"].published_al_3f4_nh, 1250.0)
        self.assertEqual(CORES["RM8I"].published_al_3f4_nh, 1700.0)
        self.assertEqual(CORES["RM10I"].published_al_3f4_nh, 2150.0)
        self.assertGreaterEqual(
            MATERIALS["ferroxcube_4c65"].tan_delta_over_mui_1mhz, 60.0e-6
        )
        self.assertIn(46, LITZ_AWG_MM)

    def test_coil_datasheets_packing_sensitivity_and_thermal_fail_closed(self) -> None:
        val = validate_coil_datasheets()
        self.assertLess(val["air_solenoid_fem_vs_fasthenry_pct"], 2.5)
        self.assertLess(val["rm6_3f4_al_err_pct"], 2.5)
        self.assertLess(val["rm8_3f4_al_err_pct"], 2.5)
        self.assertLess(val["coil_mesh_convergence"]["max_mesh_err_pct"], 1.5)
        st = val["steinmetz_high_b_3f4_check"]
        self.assertTrue(st["steinmetz_activated"])
        self.assertTrue(st["thermal_converged"])
        self.assertFalse(st["thermal_runaway"])
        self.assertLess(st["temp_c"], 175.0)
        rp = val["coil_thermal_runaway_probe"]
        self.assertFalse(rp["thermal_converged"])
        self.assertTrue(rp["thermal_runaway"])

        self.assertLess(val["ungapped_fair_rite_67_rm6"]["q_eff"], 100.0)
        self.assertGreater(
            val["gapped_ferroxcube_4c65_rm8_litz_nominal_65e6"]["q_eff"], 220.0
        )
        self.assertGreater(
            val["gapped_ferroxcube_4c65_rm8_litz_worst_80e6"]["q_eff"], 190.0
        )
        self.assertGreater(val["gapped_ferroxcube_3f4_rm8_litz"]["q_eff"], 180.0)

        overflow_design = CoilDesign(
            "RM6I",
            "ferroxcube_4c65",
            60,
            0.5,
            0.0633,
            120,
            0.4,
            1.0e6,
            bobbin_sections=2,
        )
        with self.assertRaises(ValueError):
            solve_rm_coil(overflow_design)

        d67 = CoilDesign(
            "RM8I",
            "ferroxcube_4c65",
            67,
            2.07,
            0.03214,
            95,
            0.56,
            1.0e6,
            bobbin_sections=2,
        )
        fits_67, nl_67, _, _, _, _, _ = check_rm_window_fit(d67, CORES["RM8I"])
        self.assertTrue(fits_67)
        self.assertEqual(nl_67, 5)

        d_loss = CoilDesign(
            "RM10I",
            "ferroxcube_3f4",
            75,
            2.5,
            0.033,
            64,
            0.45,
            1.0e6,
            bobbin_sections=2,
            tan_delta_ins=0.008,
        )
        d_zero = CoilDesign(
            "RM10I",
            "ferroxcube_3f4",
            75,
            2.5,
            0.033,
            64,
            0.45,
            1.0e6,
            bobbin_sections=2,
            tan_delta_ins=0.0,
        )
        r_loss = solve_rm_coil(d_loss)
        r_zero = solve_rm_coil(d_zero)
        self.assertGreater(r_loss.r_diel_ohm, 0.25)
        self.assertEqual(r_zero.r_diel_ohm, 0.0)
        self.assertGreater(r_zero.q_eff, r_loss.q_eff + 5.0)

        d_1s = CoilDesign(
            "RM8I", "ferroxcube_4c65", 36, 1.5, 0.035, 60, 0.4, 1.0e6, bobbin_sections=1
        )
        d_2s = CoilDesign(
            "RM8I", "ferroxcube_4c65", 36, 1.5, 0.035, 60, 0.4, 1.0e6, bobbin_sections=2
        )
        r_1s = solve_rm_coil(d_1s)
        r_2s = solve_rm_coil(d_2s)
        self.assertGreater(r_1s.c_par_pf, r_2s.c_par_pf * 1.5)
        self.assertGreater(r_2s.srf_mhz, r_1s.srf_mhz * 1.2)

        air_s = solve_coil_fem(
            CoilDesign(
                "AIR_SOLENOID",
                "air",
                34,
                0.0,
                0.0398,
                80,
                0.0,
                1.0e6,
                air_radius_mm=11.0,
                air_length_mm=18.0,
            )
        )
        self.assertGreater(air_s.q_eff, 220.0)
        self.assertGreater(air_s.srf_mhz, 6.0)
        self.assertTrue(air_s.thermal_converged)

    def test_rf_mesh_g1_overlap_sensitivity_glass_vs_silicon_and_htree(self) -> None:
        conv = verify_rf_mesh_convergence()
        self.assertLess(conv["max_mesh_err_pct"], 1.0)

        base_d = InterposerCoilDesign(
            1500.0, 85.0, 32.0, 3.0, 22.0, 380.0, 18.0, 40.0, 500.0e6, "glass"
        )
        res_g1 = solve_interposer_coil(base_d, include_ground_plane=True)
        res_nog1 = solve_interposer_coil(base_d, include_ground_plane=False)
        res_gnh1 = solve_interposer_coil(base_d, include_ground_plane=True, gnd_nh=1)
        self.assertLess(res_g1.l_peec_nh, res_nog1.l_peec_nh * 0.94)
        self.assertGreater(
            abs(res_g1.r_peec_ohm - res_gnh1.r_peec_ohm) / res_g1.r_peec_ohm, 0.01
        )

        tight_ov_d = InterposerCoilDesign(
            1500.0, 85.0, 32.0, 3.0, 22.0, 380.0, 6.0, 40.0, 500.0e6, "glass"
        )
        res_tight = solve_interposer_coil(tight_ov_d)
        self.assertGreater(res_tight.c_ov_ff, res_g1.c_ov_ff * 2.1)
        self.assertGreater(res_tight.c_par_ff, res_g1.c_par_ff * 1.2)
        self.assertLess(res_tight.srf_ghz, res_g1.srf_ghz * 0.92)

        hot_d = InterposerCoilDesign(
            1500.0,
            85.0,
            32.0,
            3.0,
            22.0,
            380.0,
            18.0,
            40.0,
            500.0e6,
            "glass",
            temp_c=65.0,
        )
        res_hot = solve_interposer_coil(hot_d)
        self.assertGreater(res_hot.r_peec_ohm, res_g1.r_peec_ohm * 1.04)
        self.assertLess(res_hot.q_factor, res_g1.q_factor * 0.96)

        cmp_res = compare_glass_vs_silicon()
        q_si = cmp_res["silicon_500mhz"]["q_factor"]
        q_gl = cmp_res["glass_500mhz"]["q_factor"]
        self.assertGreater(q_si, 2.0)
        self.assertGreater(q_gl, 45.0)
        self.assertGreater(q_gl, q_si * 2.5)

        ht = analyze_htree_shielding()
        self.assertGreater(ht["crosstalk_reduction_fixed_pitch_x"], 10.0)
        self.assertGreater(
            ht["crosstalk_reduction_vs_min_pitch_x"],
            ht["crosstalk_reduction_fixed_pitch_x"],
        )
        self.assertGreater(ht["loop_inductance_reduction_same_return_pct"], 25.0)

    def test_thermal_fail_closed_nan_mesh_and_lock_margins(self) -> None:
        val = validate_thermal_vs_1d_lumped()
        self.assertLess(val["uniform_1d_max_err_pct"], 0.5)
        self.assertLess(val["thermal_mesh_convergence"]["max_mesh_err_pct"], 1.0)
        probe = val["runaway_fail_closed_probe"]
        self.assertIs(probe["converged"], False)
        self.assertIs(probe["runaway"], True)
        self.assertIs(probe["detune_spread_is_nan"], True)
        self.assertIs(probe["max_abs_detune_is_nan"], True)
        self.assertEqual(probe["lock_margin_rel"], 0.0)
        self.assertEqual(probe["lock_margin_abs"], 0.0)

        raw_run = solve_stack_thermal_fem(
            StackThermalDesign(
                tiers=12,
                hotspot_ratio=2.8,
                tsv_area_frac=0.02,
                p_circ_per_tier_w=35.0,
                p_active_per_tier_w=3.0,
                p_leak_ref_per_tier_w=0.25,
                h_sink_w_m2k=6000.0,
            ),
            n_xy=6,
        )
        self.assertTrue(raw_run.runaway)
        self.assertTrue(math.isnan(raw_run.tier_detune_spread_ppm))
        self.assertTrue(math.isnan(raw_run.max_abs_detune_ppm))
        self.assertTrue(all(math.isnan(v) for v in raw_run.tier_detune_ppm))

        res = solve_stack_thermal_fem(
            StackThermalDesign(
                tiers=10,
                tsv_area_frac=0.06,
                p_circ_per_tier_w=24.0,
                p_active_per_tier_w=1.5,
            ),
            n_xy=6,
        )
        self.assertTrue(res.converged)
        self.assertFalse(res.runaway)
        self.assertGreater(res.tier_mean_dt_k[-1], res.tier_mean_dt_k[0])
        self.assertGreater(res.lock_margin_rel, res.lock_margin_abs)
        self.assertLess(res.residual_k, 1.0e-4)

    def test_pipeline_signoff_interface_b_and_live_json_parity(self) -> None:
        report_path = "/tmp/sim-engine2-3dem/runs/engine2_report.json"
        export_path = "/tmp/sim-engine2-3dem/runs/em3d_resonator_v1.json"
        self.assertTrue(os.path.isfile(report_path), "engine2_report.json missing")
        self.assertTrue(os.path.isfile(export_path), "em3d_resonator_v1.json missing")
        with open(report_path, encoding="utf-8") as fh:
            rep = json.load(fh)
        self.assertEqual(
            rep["optimization"]["wound_coil_1mhz"]["window_overflow_count"], 0
        )
        self.assertLess(
            rep["optimization"]["wound_coil_1mhz"]["max_top5_r_ac_cu_err_pct"], 3.0
        )
        self.assertGreaterEqual(
            rep["surrogates"]["thermal_stability_classifier"]["test_accuracy_pct"], 90.0
        )
        self.assertIn("surrogate", rep["cache_fingerprints"])
        self.assertIn("fasthenry_bin", rep["cache_fingerprints"])
        for dom in ("wound_coil_1mhz", "glass_interposer_rf", "thermal_stack"):
            top5 = rep["optimization"][dom]["top5_verified"]
            self.assertEqual(len(top5), 5)
            self.assertGreater(rep["surrogates"][dom]["n_test"], 20)
            for cand in top5:
                self.assertLess(cand["max_signoff_err_pct"], 3.0)

        with open(export_path, encoding="utf-8") as fh:
            exp = json.load(fh)
        self.assertEqual(exp["schema_version"], SCHEMA_VERSION)
        by_id = {e["id"]: e for e in exp["entries"]}
        domains_seen = set()
        gf180_high_l = []
        for entry in exp["entries"]:
            self.assertNotIn("toroid", entry["id"])
            for key in REQUIRED_FIELDS:
                self.assertIn(key, entry)
            self.assertIs(entry["verified_by_exact_pde"], True)
            self.assertIn(entry["c_p_provenance"], PDE_CP_PROVENANCES)
            self.assertLess(entry["solver_err_pct"], 3.0)
            self.assertLess(entry["mesh_err_pct"], 2.0)
            if (
                entry["domain"] == "glass_interposer_rf"
                and abs(entry["f_hz"] - 1.0e9) < 1.0e6
            ):
                self.assertLessEqual(entry["mesh_err_pct"], 1.0)
            l_h, c_f, r_ac, f_srf = (
                entry["l_h"],
                entry["c_p_f"],
                entry["r_ac_ohm"],
                entry["f_srf_hz"],
            )
            damp = max(0.05, 1.0 - (r_ac * r_ac * c_f) / max(l_h, 1.0e-18))
            f_calc = math.sqrt(damp) / (2.0 * math.pi * math.sqrt(l_h * c_f))
            self.assertLess(abs(f_calc - f_srf) / f_srf, 0.01)
            domains_seen.add(entry["domain"])
            if entry["domain"] == "wound_coil_1mhz" and 180.0e-6 <= l_h <= 900.0e-6:
                gf180_high_l.append(l_h * 1.0e6)
        self.assertEqual(
            domains_seen, {"wound_coil_1mhz", "glass_interposer_rf", "thermal_stack"}
        )
        self.assertGreaterEqual(len(gf180_high_l), 3)

        c_entry = by_id["coil_1mhz_opt_3_gf180_250uh"]
        cd = c_entry["design"]
        live_c = solve_coil_fem(
            CoilDesign(
                cd["core"],
                cd["material"],
                int(cd["turns"]),
                float(cd["air_gap_mm"]),
                float(cd["strand_diam_mm"]),
                int(cd["strands"]),
                float(cd["standoff_mm"]),
                1.0e6,
                v_ac_rms_v=float(cd["v_ac_rms_v"]),
                bobbin_sections=int(cd["bobbin_sections"]),
            )
        )
        self.assertAlmostEqual(
            live_c.l_uh * 1.0e-6, c_entry["l_h"], delta=c_entry["l_h"] * 1.0e-3
        )
        self.assertAlmostEqual(
            live_c.c_par_pf * 1.0e-12, c_entry["c_p_f"], delta=c_entry["c_p_f"] * 1.0e-3
        )
        self.assertAlmostEqual(
            live_c.q_eff, c_entry["q_eff"], delta=c_entry["q_eff"] * 1.0e-3
        )

        rf_entry = by_id["glass_rf_opt_2_500mhz"]
        rd = rf_entry["design"]
        live_rf = solve_interposer_coil(
            InterposerCoilDesign(
                float(rd["outer_diam_um"]),
                float(rd["trace_w_um"]),
                float(rd["space_um"]),
                float(rd["turns"]),
                float(rd["cu_thick_um"]),
                float(rd["glass_thick_um"]),
                float(rd["underpass_gap_um"]),
                40.0,
                float(rd["freq_ghz"]) * 1.0e9,
                substrate="glass",
            )
        )
        self.assertAlmostEqual(
            live_rf.l_peec_nh * 1.0e-9, rf_entry["l_h"], delta=rf_entry["l_h"] * 1.0e-3
        )
        self.assertAlmostEqual(
            live_rf.r_dc_ohm, rf_entry["r_dc_ohm"], delta=rf_entry["r_dc_ohm"] * 1.0e-3
        )
        self.assertAlmostEqual(
            live_rf.c_par_ff * 1.0e-15,
            rf_entry["c_p_f"],
            delta=rf_entry["c_p_f"] * 1.0e-3,
        )
        self.assertAlmostEqual(
            live_rf.q_factor, rf_entry["q_eff"], delta=rf_entry["q_eff"] * 1.0e-3
        )

        th_entry = by_id["thermal_stack_8tier_opt_1"]
        td = th_entry["design"]
        fw = th_entry["fixed_workload_spec"]
        live_th = solve_stack_thermal_fem(
            StackThermalDesign(
                tiers=int(td["tiers"]),
                die_side_mm=10.0,
                si_thick_um=float(td["si_thick_um"]),
                beol_bond_thick_um=float(td["beol_bond_thick_um"]),
                tsv_area_frac=float(td["tsv_area_frac"]),
                p_circ_per_tier_w=float(fw["p_circ_per_tier_w"]),
                p_active_per_tier_w=float(fw["p_active_per_tier_w"]),
                q_tank_ref=float(fw["q_tank_ref_25c"]),
                p_leak_ref_per_tier_w=0.14,
                hotspot_ratio=float(fw["hotspot_ratio"]),
                h_sink_w_m2k=float(td["h_sink_w_m2k"]),
                ambient_c=25.0,
            ),
            n_xy=6,
        )
        self.assertAlmostEqual(live_th.max_dt_k, th_entry["delta_t_k"], delta=0.05)
        self.assertLess(th_entry["q_thermal_derated"], live_rf.q_factor * 0.985)

    def test_interface_b_q_basis_and_port_admittance_no_double_count(self) -> None:
        export_path = "/tmp/sim-engine2-3dem/runs/em3d_resonator_v1.json"
        with open(export_path, encoding="utf-8") as fh:
            exp = json.load(fh)
        wound_count = 0
        for entry in exp["entries"]:
            f_hz = float(entry["f_hz"])
            l_h = float(entry["l_h"])
            r_ac = float(entry["r_ac_ohm"])
            c_f = float(entry["c_p_f"])
            q_eff = float(entry["q_eff"])
            q_wind = float(entry["q_winding"])
            f_srf = float(entry["f_srf_hz"])
            q_wind_calc = (2.0 * math.pi * f_hz * l_h) / r_ac
            self.assertLess(abs(q_wind - q_wind_calc) / q_wind_calc, 1.0e-4)
            if entry["domain"] == "wound_coil_1mhz":
                wound_count += 1
                self.assertEqual(entry["q_eff_basis"], "port_with_cp")
                w = 2.0 * math.pi * f_hz
                y_port = 1.0 / complex(r_ac, w * l_h) + complex(0.0, w * c_f)
                z_port = 1.0 / y_port
                q_port = z_port.imag / z_port.real
                self.assertLess(abs(q_port - q_eff) / q_eff, 1.0e-3)
                self.assertGreater(q_wind, q_eff)
                self.assertAlmostEqual(
                    q_eff / q_wind, 1.0 - (f_hz / f_srf) ** 2, delta=1.0e-3
                )
            elif entry["domain"] == "glass_interposer_rf":
                self.assertEqual(entry["q_eff_basis"], "port_with_cp")
                self.assertGreater(q_wind, q_eff)
            else:
                self.assertEqual(entry["q_eff_basis"], "port_with_cp_at_25c")
                self.assertGreater(q_wind, float(entry["q_thermal_derated"]))
        self.assertEqual(wound_count, 6)


if __name__ == "__main__":
    unittest.main()
