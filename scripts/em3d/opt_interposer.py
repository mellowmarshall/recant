from __future__ import annotations

import time
from concurrent.futures import ProcessPoolExecutor

import numpy as np
import torch

from .datasets import _eval_interposer_geom, _worker_nice
from .fasthenry import DEFAULT_FASTHENRY_BIN, RF_DEFAULT_GND_NH
from .interposer_em import (
    InterposerCoilDesign,
    measure_rf_mesh_error,
    solve_interposer_coil,
)
from .surrogate_model import EnsembleSurrogate, PhysicsResidualSurrogate

PROCESS_LIMITS = {
    "outer_diam_um": [900.0, 1980.0],
    "trace_w_um": [35.0, 140.0],
    "space_um": [16.0, 44.0],
    "turns": [1.5, 4.0],
    "cu_thick_um": [12.0, 25.0],
    "glass_thick_um": [240.0, 480.0],
    "underpass_gap_um": [10.0, 22.0],
    "min_inner_diam_um": 270.0,
    "ground_plane_role": "induced_eddy_plane_not_port_return",
    "ground_plane_thick_um": 10.0,
    "ground_plane_nhinc": RF_DEFAULT_GND_NH,
}


def _pct_err(pred: float, exact: float) -> float:
    return abs(pred - exact) / max(abs(exact), 1.0e-12) * 100.0


def _sample_interposer_pool(
    n_candidates: int, target_freqs: list[float], rng: np.random.Generator
) -> np.ndarray:
    rows: list[list[float]] = []
    while len(rows) < n_candidates:
        m = n_candidates
        od = rng.uniform(900.0, 1980.0, size=m)
        tw = rng.uniform(35.0, 140.0, size=m)
        sp = rng.uniform(16.0, 44.0, size=m)
        turns = np.round(rng.uniform(1.5, 4.0, size=m) * 4.0) / 4.0
        cu_t = rng.uniform(12.0, 25.0, size=m)
        gl_t = rng.uniform(240.0, 480.0, size=m)
        ug = rng.uniform(10.0, 22.0, size=m)
        f_ghz = rng.choice(target_freqs, size=m)
        inner = od - 2.0 * turns * (tw + sp)
        ok = inner >= np.maximum(270.0, 3.6 * tw)
        valid = np.column_stack(
            [od[ok], tw[ok], sp[ok], turns[ok], cu_t[ok], gl_t[ok], ug[ok], f_ghz[ok]]
        )
        rows.extend(valid[: n_candidates - len(rows)].tolist())
    return np.asarray(rows[:n_candidates], dtype=np.float32)


def generate_interposer_enrichment(
    model: EnsembleSurrogate,
    n_geoms: int = 30,
    workers: int = 3,
    seed: int = 299,
    fasthenry_bin: str = DEFAULT_FASTHENRY_BIN,
) -> tuple[np.ndarray, np.ndarray]:
    rng = np.random.default_rng(seed)
    device = next(model.parameters()).device
    band_specs = [
        (0.25, 0.14, 7.0, 17.5, 2.1),
        (0.50, 0.28, 6.0, 15.5, 2.2),
        (0.65, 0.42, 5.0, 14.0, 2.2),
        (0.85, 0.58, 4.0, 12.5, 2.2),
        (1.00, 0.74, 3.5, 11.5, 2.2),
    ]
    pool_x = _sample_interposer_pool(8000, [s[0] for s in band_specs], rng)
    with torch.no_grad():
        out, unc = model.predict_with_uncertainty(
            torch.tensor(pool_x, dtype=torch.float32, device=device)
        )
        q_p = out["q_factor"].cpu().numpy()
        l_p = out["l_peec_nh"].cpu().numpy()
        srf_p = out["srf_ghz"].cpu().numpy()
        u_p = unc.cpu().numpy()

    picked: list[np.ndarray] = []
    per_band = max(1, n_geoms // len(band_specs))
    for b_idx, (f_tgt, w_fp, l_lo, l_hi, srf_m) in enumerate(band_specs):
        feas = (
            (np.abs(pool_x[:, 7] - f_tgt) < 0.02)
            & (l_p >= l_lo)
            & (l_p <= l_hi)
            & (srf_p >= srf_m * f_tgt)
        )
        idxs = np.where(feas)[0]
        if idxs.size < per_band:
            idxs = np.where(np.abs(pool_x[:, 7] - f_tgt) < 0.02)[0]
        acq = (
            (q_p[idxs] / 85.0)
            + 10.0 * u_p[idxs]
            - w_fp * ((pool_x[idxs, 0] * 1.0e-3) ** 2) / 3.8
        )
        order = idxs[np.argsort(-acq)]
        target_total = (
            n_geoms if b_idx == len(band_specs) - 1 else (b_idx + 1) * per_band
        )
        for ci in order:
            g = pool_x[ci, :7]
            if all(
                abs(g[0] - p[0]) / 220.0
                + abs(g[1] - p[1]) / 18.0
                + abs(g[3] - p[3]) / 0.5
                + abs(g[5] - p[5]) / 60.0
                > 0.55
                for p in picked
            ):
                picked.append(g.copy())
                if len(picked) >= target_total:
                    break

    tasks = [
        (
            float(g[0]),
            float(g[1]),
            float(g[2]),
            float(g[3]),
            float(g[4]),
            float(g[5]),
            float(g[6]),
            fasthenry_bin,
        )
        for g in picked
    ]
    xs: list[list[float]] = []
    ys: list[list[float]] = []
    with ProcessPoolExecutor(
        max_workers=max(1, workers), initializer=_worker_nice
    ) as ex:
        for batch in ex.map(_eval_interposer_geom, tasks):
            for x, y in batch:
                xs.append(x)
                ys.append(y)
    return np.asarray(xs, dtype=np.float64), np.asarray(ys, dtype=np.float64)


def _mesh_check_worker(args: tuple[InterposerCoilDesign, str]) -> dict[str, float]:
    design, fh_bin = args
    return measure_rf_mesh_error(design, fasthenry_bin=fh_bin)


def optimize_interposer_spirals(
    model: PhysicsResidualSurrogate | EnsembleSurrogate,
    n_candidates: int = 12000,
    seed: int = 212,
    workers: int = 3,
    fasthenry_bin: str = DEFAULT_FASTHENRY_BIN,
) -> dict[str, object]:
    t0 = time.perf_counter()
    rng = np.random.default_rng(seed)
    device = next(model.parameters()).device

    specs = [
        (0.25, 0.14, 7.0, 17.5, 2.2),
        (0.50, 0.28, 6.0, 15.5, 2.3),
        (0.65, 0.42, 5.0, 14.0, 2.3),
        (0.85, 0.58, 4.0, 12.5, 2.3),
        (1.00, 0.74, 3.5, 11.5, 2.3),
    ]
    target_freqs = [s[0] for s in specs]
    x_cand = _sample_interposer_pool(n_candidates, target_freqs, rng)
    xt = torch.tensor(x_cand, dtype=torch.float32, device=device)
    with torch.no_grad():
        if isinstance(model, EnsembleSurrogate):
            out, unc = model.predict_with_uncertainty(xt)
            u_p = unc.cpu().numpy()
        else:
            out = model(xt)
            u_p = np.zeros(n_candidates, dtype=np.float32)
        q_p = out["q_factor"].cpu().numpy()
        l_p = out["l_peec_nh"].cpu().numpy()
        srf_p = out["srf_ghz"].cpu().numpy()

    foot_p = (x_cand[:, 0] * 1.0e-3) ** 2
    lo = torch.tensor([900.0, 35.0, 16.0, 1.5, 12.0, 240.0, 10.0], device=device)
    hi = torch.tensor([1980.0, 140.0, 44.0, 4.0, 25.0, 480.0, 22.0], device=device)
    span = hi - lo

    refined: list[tuple[InterposerCoilDesign, np.ndarray]] = []
    for f_tgt, w_fp, l_lo, l_hi, srf_mult in specs:
        mask = (
            (np.abs(x_cand[:, 7] - f_tgt) < 0.02)
            & (srf_p >= srf_mult * f_tgt)
            & (l_p >= l_lo)
            & (l_p <= l_hi)
        )
        idxs = np.where(mask)[0]
        if idxs.size == 0:
            idxs = np.where(
                (np.abs(x_cand[:, 7] - f_tgt) < 0.02) & (srf_p >= 2.0 * f_tgt)
            )[0]
        if idxs.size == 0:
            idxs = np.where(np.abs(x_cand[:, 7] - f_tgt) < 0.02)[0]
        score = q_p[idxs] / 85.0 - w_fp * (foot_p[idxs] / 3.8) - 4.0 * u_p[idxs]
        best_row = x_cand[idxs[int(np.argmax(score))]].copy()

        u0 = torch.clamp(
            (torch.tensor(best_row[:7], dtype=torch.float32, device=device) - lo)
            / span,
            0.02,
            0.98,
        )
        u_opt = u0.clone().detach().requires_grad_(True)
        f_fix = torch.tensor([f_tgt], dtype=torch.float32, device=device)
        opt = torch.optim.Adam([u_opt], lr=0.018)
        for _ in range(35):
            opt.zero_grad()
            uc = torch.clamp(u_opt, 0.0, 1.0)
            zc = lo + uc * span
            inner_t = zc[0] - 2.0 * zc[3] * (zc[1] + zc[2])
            xv = torch.cat([zc, f_fix], dim=0).unsqueeze(0)
            if isinstance(model, EnsembleSurrogate):
                pr, u_t = model.predict_with_uncertainty(xv)
                pen_u = 4.0 * u_t[0]
            else:
                pr = model(xv)
                pen_u = torch.tensor(0.0, device=device)
            pen_in = (
                torch.relu(
                    torch.maximum(torch.tensor(270.0, device=device), 3.6 * zc[1])
                    - inner_t
                )
                ** 2
                * 0.01
            )
            pen_srf = torch.relu(srf_mult * f_tgt - pr["srf_ghz"][0]) ** 2 * 10.0
            pen_l = (
                torch.relu(l_lo - pr["l_peec_nh"][0]) ** 2 * 2.0
                + torch.relu(pr["l_peec_nh"][0] - l_hi) ** 2 * 1.0
            )
            obj = (
                -(pr["q_factor"][0] / 85.0)
                + w_fp * ((zc[0] * 1.0e-3) ** 2) / 3.8
                + pen_u
                + pen_in
                + pen_srf
                + pen_l
            )
            obj.backward()
            opt.step()
            with torch.no_grad():
                u_opt.copy_(torch.clamp(u_opt, 0.0, 1.0))

        zf = (lo + torch.clamp(u_opt.detach(), 0.0, 1.0) * span).cpu().numpy()
        turns_q = float(round(float(zf[3]) * 4.0) / 4.0)
        od_q = max(
            float(zf[0]),
            2.0 * turns_q * (float(zf[1]) + float(zf[2]))
            + max(270.0, 3.6 * float(zf[1])),
        )
        od_q = min(1980.0, od_q)
        row_disc = np.array(
            [
                od_q,
                float(zf[1]),
                float(zf[2]),
                turns_q,
                float(zf[4]),
                float(zf[5]),
                float(zf[6]),
                f_tgt,
            ],
            dtype=np.float32,
        )
        design = InterposerCoilDesign(
            outer_diam_um=round(od_q, 2),
            trace_w_um=round(float(zf[1]), 2),
            space_um=round(float(zf[2]), 2),
            turns=turns_q,
            cu_thick_um=round(float(zf[4]), 2),
            glass_thick_um=round(float(zf[5]), 2),
            underpass_gap_um=round(float(zf[6]), 2),
            tsv_diam_um=40.0,
            freq_hz=f_tgt * 1.0e9,
            substrate="glass",
        )
        refined.append((design, row_disc))

    search_s = time.perf_counter() - t0
    mesh_tasks = [(d, fasthenry_bin) for d, _ in refined]
    mesh_workers = max(1, min(2, workers, len(mesh_tasks)))
    with ProcessPoolExecutor(max_workers=mesh_workers, initializer=_worker_nice) as ex:
        mesh_checks = list(ex.map(_mesh_check_worker, mesh_tasks))

    verified: list[dict[str, object]] = []
    for rank, ((design, row_disc), mchk) in enumerate(zip(refined, mesh_checks), 1):
        with torch.no_grad():
            pr = model(
                torch.tensor(row_disc, dtype=torch.float32, device=device).unsqueeze(0)
            )
        exact = solve_interposer_coil(design, fasthenry_bin=fasthenry_bin)
        hot = solve_interposer_coil(
            InterposerCoilDesign(
                design.outer_diam_um,
                design.trace_w_um,
                design.space_um,
                design.turns,
                design.cu_thick_um,
                design.glass_thick_um,
                design.underpass_gap_um,
                design.tsv_diam_um,
                design.freq_hz,
                substrate="glass",
                temp_c=65.0,
            ),
            fasthenry_bin=fasthenry_bin,
        )
        pred_l = float(pr["l_peec_nh"][0].item())
        pred_r = float(pr["r_eff_ohm"][0].item())
        pred_q = float(pr["q_factor"][0].item())
        pred_srf = float(pr["srf_ghz"][0].item())
        errs = {
            "l_err_pct": round(_pct_err(pred_l, exact.l_peec_nh), 3),
            "r_err_pct": round(_pct_err(pred_r, exact.r_eff_ohm), 3),
            "q_err_pct": round(_pct_err(pred_q, exact.q_factor), 3),
            "srf_err_pct": round(_pct_err(pred_srf, exact.srf_ghz), 3),
        }
        max_err = max(
            errs["l_err_pct"], errs["r_err_pct"], errs["q_err_pct"], errs["srf_err_pct"]
        )
        verified.append(
            {
                "id": f"glass_rf_opt_{rank}_{int(round(design.freq_hz * 1e-6))}mhz",
                "design": {
                    "outer_diam_um": design.outer_diam_um,
                    "trace_w_um": design.trace_w_um,
                    "space_um": design.space_um,
                    "turns": design.turns,
                    "cu_thick_um": design.cu_thick_um,
                    "glass_thick_um": design.glass_thick_um,
                    "underpass_gap_um": design.underpass_gap_um,
                    "freq_ghz": round(design.freq_hz * 1.0e-9, 3),
                    "ground_plane_modeled": True,
                    "ground_plane_role": "induced_eddy_plane_not_port_return",
                    "ground_plane_thick_um": 10.0,
                    "ground_plane_nhinc": RF_DEFAULT_GND_NH,
                },
                "surrogate": {
                    "l_peec_nh": round(pred_l, 4),
                    "r_eff_ohm": round(pred_r, 4),
                    "q_factor": round(pred_q, 3),
                    "srf_ghz": round(pred_srf, 3),
                },
                "exact_pde": exact.to_dict(),
                "q_at_65c": round(hot.q_factor, 3),
                "mesh_convergence": mchk,
                "mesh_err_pct": mchk["max_mesh_err_pct"],
                "errors": errs,
                "max_signoff_err_pct": round(max_err, 3),
            }
        )
    return {
        "candidates_searched": n_candidates,
        "search_time_s": round(search_s, 3),
        "process_limits": PROCESS_LIMITS,
        "top5_verified": verified,
        "max_top5_signoff_err_pct": round(
            max(v["max_signoff_err_pct"] for v in verified), 3
        ),
        "max_top5_q_err_pct": round(max(v["errors"]["q_err_pct"] for v in verified), 3),
        "max_top5_mesh_err_pct": round(max(v["mesh_err_pct"] for v in verified), 4),
    }
