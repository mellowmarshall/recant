from __future__ import annotations

import time

import numpy as np
import torch

from .coil_catalog import CORES, MATERIALS
from .coil_fem import CoilDesign, check_rm_window_fit
from .coil_validate import measure_coil_mesh_error, solve_coil_fem
from .datasets import COIL_CORE_LIST, COIL_MAT_LIST, coil_feature_vector
from .surrogate_model import EnsembleSurrogate, PhysicsResidualSurrogate


def _pct_err(pred: float, exact: float) -> float:
    return abs(pred - exact) / max(abs(exact), 1.0e-12) * 100.0


def _litz_label(strands: int, strand_diam_mm: float) -> str:
    awg = (
        48
        if strand_diam_mm < 0.0355
        else (46 if strand_diam_mm < 0.045 else (44 if strand_diam_mm < 0.056 else 42))
    )
    return f"{strands}/{awg} AWG Litz ({strands} x {strand_diam_mm:.4f} mm)"


def optimize_wound_coils(
    model: PhysicsResidualSurrogate | EnsembleSurrogate,
    n_candidates: int = 12000,
    seed: int = 111,
) -> dict[str, object]:
    t0 = time.perf_counter()
    rng = np.random.default_rng(seed)
    device = next(model.parameters()).device

    cand_designs: list[CoilDesign] = []
    cand_rows: list[list[float]] = []
    attempts = 0
    while len(cand_rows) < n_candidates and attempts < n_candidates * 5:
        attempts += 1
        c_i = int(rng.integers(0, 3))
        core = CORES[COIL_CORE_LIST[c_i]]
        m_i = int(rng.integers(1, 3))
        t_max = 48 if c_i == 0 else (88 if c_i == 1 else 104)
        turns = int(rng.integers(16, t_max + 1))
        gap = float(rng.uniform(0.25, core.max_gap_mm * 0.92))
        strand_d = float(rng.uniform(0.032, 0.056))
        strands = int(rng.integers(24, 102))
        standoff = float(rng.uniform(0.20, 0.95))
        sec = int(rng.choice([2, 3])) if c_i == 2 else 2
        d = CoilDesign(
            COIL_CORE_LIST[c_i],
            COIL_MAT_LIST[m_i],
            turns,
            round(gap, 4),
            round(strand_d, 5),
            strands,
            round(standoff, 4),
            1.0e6,
            bobbin_sections=sec,
        )
        fits, _, _, _, _, _, _ = check_rm_window_fit(d, core)
        if not fits:
            continue
        cand_designs.append(d)
        cand_rows.append(coil_feature_vector(d))

    x_cand = np.asarray(cand_rows, dtype=np.float32)
    xt = torch.tensor(x_cand, dtype=torch.float32, device=device)
    with torch.no_grad():
        if isinstance(model, EnsembleSurrogate):
            out, unc = model.predict_with_uncertainty(xt)
            u_p = unc.cpu().numpy()
        else:
            out = model(xt)
            u_p = np.zeros(len(cand_rows), dtype=np.float32)
        q_p = out["q_eff"].cpu().numpy()
        l_p = out["l_uh"].cpu().numpy()
        srf_p = out["srf_mhz"].cpu().numpy()

    bands = [
        ("coil_1mhz_opt_1_rm6_band", 35.0, 95.0, 0, None, 8.0),
        ("coil_1mhz_opt_2_rm8_3f4_stock", 60.0, 165.0, 1, 2, 6.5),
        ("coil_1mhz_opt_3_gf180_250uh", 190.0, 320.0, 1, None, 4.0),
        ("coil_1mhz_opt_4_gf180_480uh", 360.0, 580.0, 2, 2, 3.0),
        ("coil_1mhz_opt_5_gf180_750uh", 660.0, 860.0, 2, None, 2.4),
    ]

    chosen: list[tuple[str, CoilDesign, np.ndarray]] = []
    for cid, l_lo, l_hi, req_core, req_mat, min_srf in bands:
        mask = (
            (l_p >= l_lo)
            & (l_p <= l_hi)
            & (srf_p >= min_srf)
            & (x_cand[:, 0] == req_core)
        )
        if req_mat is not None:
            mask = mask & (x_cand[:, 1] == req_mat)
        idxs = np.where(mask)[0]
        if idxs.size == 0:
            idxs = np.where((l_p >= l_lo) & (l_p <= l_hi) & (srf_p >= min_srf))[0]
        if idxs.size == 0:
            idxs = np.argsort(-q_p)[:50]
        score = q_p[idxs] / 300.0 - 7.5 * u_p[idxs]
        best_i = int(idxs[int(np.argmax(score))])
        base_d = cand_designs[best_i]
        base_row = x_cand[best_i].copy()
        core = CORES[base_d.core_name]

        z_gap = torch.tensor(
            [base_row[3], base_row[6]],
            dtype=torch.float32,
            device=device,
            requires_grad=True,
        )
        lo_g = torch.tensor([0.22, 0.20], device=device)
        hi_g = torch.tensor([core.max_gap_mm * 0.94, 1.00], device=device)
        base_t = torch.tensor(base_row, dtype=torch.float32, device=device)
        opt = torch.optim.Adam([z_gap], lr=0.015)
        for _ in range(30):
            opt.zero_grad()
            zc = torch.clamp(z_gap, lo_g, hi_g)
            xv = base_t.clone()
            xv[3] = zc[0]
            xv[6] = zc[1]
            if isinstance(model, EnsembleSurrogate):
                pr, u_t = model.predict_with_uncertainty(xv.unsqueeze(0))
                pen_u = 7.5 * u_t[0]
            else:
                pr = model(xv.unsqueeze(0))
                pen_u = torch.tensor(0.0, device=device)
            pen_l = (
                torch.relu(l_lo - pr["l_uh"][0]) ** 2 * 0.5
                + torch.relu(pr["l_uh"][0] - l_hi) ** 2 * 0.5
            )
            pen_srf = torch.relu(min_srf - pr["srf_mhz"][0]) ** 2 * 5.0
            obj = -(pr["q_eff"][0] / 300.0) + pen_u + pen_l + pen_srf
            obj.backward()
            opt.step()
            with torch.no_grad():
                z_gap.copy_(torch.clamp(z_gap, lo_g, hi_g))

        zf = z_gap.detach().cpu().numpy()
        ref_d = CoilDesign(
            core_name=base_d.core_name,
            material_name=base_d.material_name,
            turns=base_d.turns,
            air_gap_mm=round(float(zf[0]), 4),
            strand_diam_mm=base_d.strand_diam_mm,
            strands=base_d.strands,
            standoff_mm=round(float(zf[1]), 4),
            freq_hz=1.0e6,
            bobbin_sections=base_d.bobbin_sections,
        )
        fits, _, _, _, _, _, _ = check_rm_window_fit(ref_d, core)
        final_d = ref_d if fits else base_d
        chosen.append(
            (cid, final_d, np.asarray(coil_feature_vector(final_d), dtype=np.float32))
        )

    search_s = time.perf_counter() - t0
    verified: list[dict[str, object]] = []
    for cid, design, row_vec in chosen:
        with torch.no_grad():
            pr = model(
                torch.tensor(row_vec, dtype=torch.float32, device=device).unsqueeze(0)
            )
        exact = solve_coil_fem(design)
        mchk = measure_coil_mesh_error(design, std_res=exact)
        hot = solve_coil_fem(
            CoilDesign(
                design.core_name,
                design.material_name,
                design.turns,
                design.air_gap_mm,
                design.strand_diam_mm,
                design.strands,
                design.standoff_mm,
                design.freq_hz,
                design.v_ac_rms_v,
                design.ambient_c + 40.0,
                bobbin_sections=design.bobbin_sections,
            )
        )
        worst = solve_coil_fem(
            CoilDesign(
                design.core_name,
                design.material_name,
                design.turns,
                design.air_gap_mm,
                design.strand_diam_mm,
                design.strands,
                design.standoff_mm,
                design.freq_hz,
                design.v_ac_rms_v,
                design.ambient_c,
                bobbin_sections=design.bobbin_sections,
                worst_case_core_loss=True,
            )
        )
        pred_l = float(pr["l_uh"][0].item())
        pred_r_cu = float(pr["r_ac_cu_ohm"][0].item())
        pred_r = float(pr["r_total_ohm"][0].item())
        pred_q = float(pr["q_eff"][0].item())
        pred_srf = float(pr["srf_mhz"][0].item())
        errs = {
            "l_err_pct": round(_pct_err(pred_l, exact.l_uh), 3),
            "r_ac_cu_err_pct": round(_pct_err(pred_r_cu, exact.r_ac_cu_ohm), 3),
            "r_tot_err_pct": round(_pct_err(pred_r, exact.r_total_ohm), 3),
            "q_err_pct": round(_pct_err(pred_q, exact.q_eff), 3),
            "srf_err_pct": round(_pct_err(pred_srf, exact.srf_mhz), 3),
        }
        max_err = max(errs.values())
        mat = MATERIALS[design.material_name]
        verified.append(
            {
                "id": cid,
                "design": {
                    "core": design.core_name,
                    "material": design.material_name,
                    "material_availability": mat.availability,
                    "gap_note": "custom_centerpost_grind",
                    "turns": design.turns,
                    "air_gap_mm": design.air_gap_mm,
                    "strand_diam_mm": design.strand_diam_mm,
                    "strands": design.strands,
                    "litz_construction": _litz_label(
                        design.strands, design.strand_diam_mm
                    ),
                    "standoff_mm": design.standoff_mm,
                    "bobbin_sections": design.bobbin_sections,
                    "v_ac_rms_v": design.v_ac_rms_v,
                },
                "surrogate": {
                    "l_uh": round(pred_l, 4),
                    "r_ac_cu_ohm": round(pred_r_cu, 5),
                    "r_total_ohm": round(pred_r, 5),
                    "q_eff": round(pred_q, 3),
                    "srf_mhz": round(pred_srf, 3),
                },
                "exact_pde": exact.to_dict(),
                "q_at_65c": round(hot.q_eff, 3),
                "q_worst_core_loss": round(worst.q_eff, 3),
                "mesh_convergence": mchk,
                "mesh_err_pct": mchk["max_mesh_err_pct"],
                "errors": errs,
                "max_signoff_err_pct": round(max_err, 3),
            }
        )

    air_sol = CoilDesign(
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
    air_sol_res = solve_coil_fem(air_sol)
    air_sol_mchk = measure_coil_mesh_error(air_sol, std_res=air_sol_res)
    air_sol_hot = solve_coil_fem(
        CoilDesign(
            "AIR_SOLENOID",
            "air",
            34,
            0.0,
            0.0398,
            80,
            0.0,
            1.0e6,
            ambient_c=65.0,
            air_radius_mm=11.0,
            air_length_mm=18.0,
        )
    )
    return {
        "candidates_searched": len(cand_rows),
        "search_time_s": round(search_s, 3),
        "top5_verified": verified,
        "max_top5_signoff_err_pct": round(
            max(v["max_signoff_err_pct"] for v in verified), 3
        ),
        "max_top5_r_ac_cu_err_pct": round(
            max(v["errors"]["r_ac_cu_err_pct"] for v in verified), 3
        ),
        "max_top5_q_err_pct": round(max(v["errors"]["q_err_pct"] for v in verified), 3),
        "max_top5_mesh_err_pct": round(max(v["mesh_err_pct"] for v in verified), 4),
        "window_overflow_count": sum(
            0 if v["exact_pde"]["fits_window"] else 1 for v in verified
        ),
        "air_core_fem_verified": [
            {
                "id": "coil_1mhz_air_solenoid_fem",
                "core": "AIR_SOLENOID",
                "turns": air_sol.turns,
                "strands": air_sol.strands,
                "strand_diam_mm": air_sol.strand_diam_mm,
                "litz_construction": _litz_label(
                    air_sol.strands, air_sol.strand_diam_mm
                ),
                "exact_pde": air_sol_res.to_dict(),
                "q_at_65c": round(air_sol_hot.q_eff, 3),
                "mesh_convergence": air_sol_mchk,
                "mesh_err_pct": air_sol_mchk["max_mesh_err_pct"],
            }
        ],
    }
