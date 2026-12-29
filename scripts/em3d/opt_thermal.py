from __future__ import annotations

import time

import numpy as np
import torch

from .fasthenry import DEFAULT_FASTHENRY_BIN
from .interposer_em import InterposerCoilDesign, solve_interposer_coil
from .surrogate_model import EnsembleSurrogate, PhysicsResidualSurrogate
from .surrogate_clf import ThermalStabilityClassifier
from .thermal_3d_fem import StackThermalDesign, solve_stack_thermal_fem

FIXED_P_CIRC_W = 24.0
FIXED_P_ACTIVE_W = 1.5
FIXED_HOTSPOT_RATIO = 2.0


def _pct_err(pred: float, exact: float) -> float:
    return abs(pred - exact) / max(abs(exact), 1.0e-12) * 100.0


def optimize_thermal_stacks(
    model: PhysicsResidualSurrogate | EnsembleSurrogate,
    stability_clf: ThermalStabilityClassifier,
    coupled_rf_design: InterposerCoilDesign,
    coupled_rf_q_25c: float,
    n_candidates: int = 12000,
    seed: int = 313,
    fasthenry_bin: str = DEFAULT_FASTHENRY_BIN,
) -> dict[str, object]:
    t0 = time.perf_counter()
    rng = np.random.default_rng(seed)
    device = next(model.parameters()).device

    tier_targets = [8, 9, 10, 11, 12]
    x_cand = np.column_stack(
        [
            rng.choice(tier_targets, size=n_candidates).astype(np.float64),
            rng.uniform(16.0, 48.0, size=n_candidates),
            rng.uniform(6.5, 18.0, size=n_candidates),
            rng.uniform(0.02, 0.135, size=n_candidates),
            np.full(n_candidates, FIXED_P_CIRC_W),
            np.full(n_candidates, FIXED_P_ACTIVE_W),
            np.full(n_candidates, coupled_rf_q_25c),
            np.full(n_candidates, FIXED_HOTSPOT_RATIO),
            rng.uniform(8000.0, 22500.0, size=n_candidates),
        ]
    ).astype(np.float32)

    xt = torch.tensor(x_cand, dtype=torch.float32, device=device)
    with torch.no_grad():
        p_stable = stability_clf.stable_prob(xt).cpu().numpy()
        out = model(xt)
        dt_p = out["max_dt_k"].cpu().numpy()
        det_p = out["tier_detune_spread_ppm"].cpu().numpy()
        lm_rel = out["lock_margin_rel"].cpu().numpy()

    refined: list[tuple[StackThermalDesign, np.ndarray, float]] = []
    for n_t in tier_targets:
        mask = (np.abs(x_cand[:, 0] - n_t) < 0.1) & (p_stable >= 0.95) & (lm_rel >= 2.0)
        idxs = np.where(mask)[0]
        if idxs.size == 0:
            idxs = np.where((np.abs(x_cand[:, 0] - n_t) < 0.1) & (p_stable >= 0.95))[0]
        if idxs.size == 0:
            raise RuntimeError(
                f"no thermal candidates pass strict P(stable)>=0.95 gate for {n_t} tiers"
            )
        score = (
            -(det_p[idxs] / 400.0)
            - 0.70 * (dt_p[idxs] / 45.0)
            - 1.6 * x_cand[idxs, 3]
            - 0.15 * (x_cand[idxs, 8] / 22000.0)
        )
        best_row = x_cand[idxs[int(np.argmax(score))]].copy()

        base = torch.tensor(best_row, dtype=torch.float32, device=device)
        lo = torch.tensor([16.0, 6.5, 0.02, 8000.0], device=device)
        hi = torch.tensor([48.0, 18.0, 0.13, 22500.0], device=device)
        span = hi - lo
        z0 = torch.tensor(
            [best_row[1], best_row[2], best_row[3], best_row[8]],
            dtype=torch.float32,
            device=device,
        )
        u_opt = (
            torch.clamp((z0 - lo) / span, 0.04, 0.96)
            .clone()
            .detach()
            .requires_grad_(True)
        )
        opt = torch.optim.Adam([u_opt], lr=0.025)
        for _ in range(40):
            opt.zero_grad()
            uc = torch.clamp(u_opt, 0.02, 0.98)
            zc = lo + uc * span
            xv = torch.stack(
                [
                    base[0],
                    zc[0],
                    zc[1],
                    zc[2],
                    base[4],
                    base[5],
                    base[6],
                    base[7],
                    zc[3],
                ]
            ).unsqueeze(0)
            pr = model(xv)
            st_p = stability_clf.stable_prob(xv)[0]
            pen_st = torch.relu(0.97 - st_p) ** 2 * 80.0
            pen_lock = torch.relu(2.2 - pr["lock_margin_rel"][0]) ** 2 * 4.0
            obj = (
                pr["tier_detune_spread_ppm"][0] / 400.0
                + 0.70 * pr["max_dt_k"][0] / 45.0
                + 1.6 * zc[2]
                + 0.15 * zc[3] / 22000.0
                + pen_lock
                + pen_st
            )
            obj.backward()
            opt.step()
            with torch.no_grad():
                u_opt.copy_(torch.clamp(u_opt, 0.02, 0.98))

        zf = (lo + torch.clamp(u_opt.detach(), 0.02, 0.98) * span).cpu().numpy()
        row_disc = best_row.copy()
        row_disc[0] = float(n_t)
        row_disc[1] = float(zf[0])
        row_disc[2] = float(zf[1])
        row_disc[3] = float(zf[2])
        row_disc[8] = float(zf[3])
        with torch.no_grad():
            st_final = float(
                stability_clf.stable_prob(
                    torch.tensor(
                        row_disc, dtype=torch.float32, device=device
                    ).unsqueeze(0)
                )[0].item()
            )
            if st_final < 0.95:
                row_disc = best_row.copy()
                zf = np.array(
                    [best_row[1], best_row[2], best_row[3], best_row[8]],
                    dtype=np.float32,
                )
                st_final = float(
                    stability_clf.stable_prob(
                        torch.tensor(
                            row_disc, dtype=torch.float32, device=device
                        ).unsqueeze(0)
                    )[0].item()
                )
        if st_final < 0.95:
            raise RuntimeError(
                f"refined thermal candidate failed strict P(stable)>=0.95 gate for {n_t} tiers"
            )
        design = StackThermalDesign(
            tiers=n_t,
            die_side_mm=10.0,
            si_thick_um=round(float(zf[0]), 2),
            beol_bond_thick_um=round(float(zf[1]), 2),
            tsv_area_frac=round(float(zf[2]), 4),
            p_circ_per_tier_w=FIXED_P_CIRC_W,
            p_active_per_tier_w=FIXED_P_ACTIVE_W,
            q_tank_ref=round(coupled_rf_q_25c, 3),
            p_leak_ref_per_tier_w=0.14,
            hotspot_ratio=FIXED_HOTSPOT_RATIO,
            h_sink_w_m2k=round(float(zf[3]), 1),
            ambient_c=25.0,
        )
        refined.append((design, row_disc, st_final))

    search_s = time.perf_counter() - t0
    verified: list[dict[str, object]] = []
    for rank, (design, row_disc, st_prob) in enumerate(refined, 1):
        with torch.no_grad():
            pr = model(
                torch.tensor(row_disc, dtype=torch.float32, device=device).unsqueeze(0)
            )
        exact = solve_stack_thermal_fem(design, n_xy=6)
        coupled_hot_em = solve_interposer_coil(
            InterposerCoilDesign(
                coupled_rf_design.outer_diam_um,
                coupled_rf_design.trace_w_um,
                coupled_rf_design.space_um,
                coupled_rf_design.turns,
                coupled_rf_design.cu_thick_um,
                coupled_rf_design.glass_thick_um,
                coupled_rf_design.underpass_gap_um,
                coupled_rf_design.tsv_diam_um,
                coupled_rf_design.freq_hz,
                substrate="glass",
                temp_c=design.ambient_c + exact.max_dt_k,
            ),
            fasthenry_bin=fasthenry_bin,
        )
        pred_dt = float(pr["max_dt_k"][0].item())
        pred_grad = float(pr["vertical_grad_dt_k"][0].item())
        pred_det = float(pr["tier_detune_spread_ppm"][0].item())
        pred_q = float(pr["q_eff_min"][0].item())
        errs = {
            "max_dt_err_pct": round(_pct_err(pred_dt, exact.max_dt_k), 3),
            "vert_grad_err_pct": round(
                _pct_err(pred_grad, exact.vertical_grad_dt_k), 3
            ),
            "detune_spread_err_pct": round(
                _pct_err(pred_det, exact.tier_detune_spread_ppm), 3
            ),
            "q_min_err_pct": round(_pct_err(pred_q, exact.q_eff_min), 3),
        }
        max_err = max(
            errs["max_dt_err_pct"],
            errs["vert_grad_err_pct"],
            errs["detune_spread_err_pct"],
            errs["q_min_err_pct"],
        )
        verified.append(
            {
                "id": f"thermal_stack_{design.tiers}tier_opt_{rank}",
                "fixed_workload_spec": {
                    "p_circ_per_tier_w": FIXED_P_CIRC_W,
                    "p_active_per_tier_w": FIXED_P_ACTIVE_W,
                    "hotspot_ratio": FIXED_HOTSPOT_RATIO,
                    "q_tank_ref_25c": round(coupled_rf_q_25c, 3),
                },
                "design": {
                    "tiers": design.tiers,
                    "si_thick_um": design.si_thick_um,
                    "beol_bond_thick_um": design.beol_bond_thick_um,
                    "tsv_area_frac": design.tsv_area_frac,
                    "h_sink_w_m2k": design.h_sink_w_m2k,
                },
                "stability_prob": round(st_prob, 4),
                "surrogate": {
                    "max_dt_k": round(pred_dt, 4),
                    "vertical_grad_dt_k": round(pred_grad, 4),
                    "tier_detune_spread_ppm": round(pred_det, 2),
                    "q_eff_min": round(pred_q, 3),
                },
                "exact_pde": exact.to_dict(),
                "coupled_em_at_stack_temp": {
                    "f_hz": coupled_rf_design.freq_hz,
                    "temp_c": round(design.ambient_c + exact.max_dt_k, 3),
                    "l_peec_nh": coupled_hot_em.l_peec_nh,
                    "r_peec_ohm": coupled_hot_em.r_peec_ohm,
                    "r_dc_ohm": coupled_hot_em.r_dc_ohm,
                    "r_eff_ohm": coupled_hot_em.r_eff_ohm,
                    "c_par_ff": coupled_hot_em.c_par_ff,
                    "q_factor": coupled_hot_em.q_factor,
                    "srf_ghz": coupled_hot_em.srf_ghz,
                },
                "errors": errs,
                "max_signoff_err_pct": round(max_err, 3),
            }
        )
    return {
        "candidates_searched": n_candidates,
        "search_time_s": round(search_s, 3),
        "top5_verified": verified,
        "max_top5_signoff_err_pct": round(
            max(v["max_signoff_err_pct"] for v in verified), 3
        ),
        "max_top5_detune_err_pct": round(
            max(v["errors"]["detune_spread_err_pct"] for v in verified), 3
        ),
        "max_top5_dt_err_pct": round(
            max(v["errors"]["max_dt_err_pct"] for v in verified), 3
        ),
    }
