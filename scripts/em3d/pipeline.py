from __future__ import annotations

import argparse
import hashlib
import json
import os
import time
from dataclasses import asdict

import numpy as np
import torch

from .coil_validate import validate_coil_datasheets
from .datasets import (
    generate_coil_dataset,
    generate_interposer_dataset,
    generate_thermal_dataset,
)
from .export_v1 import build_resonator_export, write_resonator_export
from .fasthenry import DEFAULT_FASTHENRY_BIN
from .host_guard import check_host_load
from .htree_3d_em import analyze_htree_shielding
from .interposer_em import (
    InterposerCoilDesign,
    compare_glass_vs_silicon,
    verify_rf_mesh_convergence,
)
from .opt_coil import optimize_wound_coils
from .opt_interposer import generate_interposer_enrichment, optimize_interposer_spirals
from .opt_thermal import optimize_thermal_stacks
from .surrogate import train_surrogate
from .surrogate_clf import train_stability_classifier
from .thermal_validate import validate_thermal_vs_1d_lumped


def _fingerprint(
    rel_paths: tuple[str, ...], tag: str, extra_files: tuple[str, ...] = ()
) -> str:
    base = os.path.dirname(os.path.abspath(__file__))
    h = hashlib.sha256(tag.encode("utf-8"))
    for name in rel_paths:
        p = os.path.join(base, name)
        with open(p, "rb") as fh:
            h.update(fh.read())
    for abs_p in extra_files:
        if os.path.isfile(abs_p):
            with open(abs_p, "rb") as fh:
                h.update(fh.read())
    return h.hexdigest()[:12]


def _load_or_build(
    cache_path: str, builder, rebuild: bool
) -> tuple[dict[str, np.ndarray], float]:
    t0 = time.perf_counter()
    if not rebuild and os.path.isfile(cache_path):
        with np.load(cache_path) as data:
            return {k: data[k] for k in data.files}, time.perf_counter() - t0
    arrays = builder()
    os.makedirs(os.path.dirname(os.path.abspath(cache_path)), exist_ok=True)
    np.savez(cache_path, **arrays)
    return arrays, time.perf_counter() - t0


def run_engine2_pipeline(
    out_dir: str = "/tmp/sim-engine2-3dem/runs",
    fasthenry_bin: str = DEFAULT_FASTHENRY_BIN,
    rebuild_datasets: bool = False,
    n_coil: int = 640,
    n_interposer_geoms: int = 85,
    n_thermal: int = 440,
    epochs: int = 1500,
    max_workers: int = 3,
) -> dict[str, object]:
    os.makedirs(out_dir, exist_ok=True)
    tel_start = check_host_load(sibling_active=True)
    workers = min(max_workers, tel_start.recommended_workers)
    use_gpu = tel_start.gpu_allowed

    t_val = time.perf_counter()
    coil_val = validate_coil_datasheets(fasthenry_bin=fasthenry_bin)
    rf_mesh_val = verify_rf_mesh_convergence(fasthenry_bin=fasthenry_bin)
    ip_cmp = compare_glass_vs_silicon(fasthenry_bin=fasthenry_bin)
    htree_val = analyze_htree_shielding(fasthenry_bin=fasthenry_bin)
    th_val = validate_thermal_vs_1d_lumped()
    val_s = time.perf_counter() - t_val

    fp_coil = _fingerprint(
        (
            "coil_catalog.py",
            "coil_cap_fem.py",
            "coil_fem.py",
            "coil_validate.py",
            "datasets.py",
        ),
        f"coil:{n_coil}",
    )
    fp_ip = _fingerprint(
        (
            "coil_catalog.py",
            "fasthenry.py",
            "interposer_cap_fem.py",
            "interposer_em.py",
            "datasets.py",
        ),
        f"ip:{n_interposer_geoms}",
        extra_files=(fasthenry_bin,),
    )
    fp_th = _fingerprint(("thermal_3d_fem.py", "datasets.py"), f"th:{n_thermal}")
    fp_surrogate = _fingerprint(
        ("surrogate_model.py", "surrogate.py", "surrogate_clf.py"), "surrogate"
    )
    fp_fh_bin = _fingerprint((), "fasthenry_bin", extra_files=(fasthenry_bin,))

    ds_coil, t_ds_coil = _load_or_build(
        os.path.join(out_dir, f"ds_coil_{fp_coil}.npz"),
        lambda: dict(
            zip(("x", "y"), generate_coil_dataset(n_samples=n_coil, workers=workers))
        ),
        rebuild_datasets,
    )
    ds_ip, t_ds_ip = _load_or_build(
        os.path.join(out_dir, f"ds_interposer_{fp_ip}.npz"),
        lambda: dict(
            zip(
                ("x", "y"),
                generate_interposer_dataset(
                    n_geoms=n_interposer_geoms,
                    workers=workers,
                    fasthenry_bin=fasthenry_bin,
                ),
            )
        ),
        rebuild_datasets,
    )
    ds_th, t_ds_th = _load_or_build(
        os.path.join(out_dir, f"ds_thermal_{fp_th}.npz"),
        lambda: dict(
            zip(
                ("x", "y", "stable"),
                generate_thermal_dataset(n_samples=n_thermal, workers=workers),
            )
        ),
        rebuild_datasets,
    )

    x_th_all, y_th_all, st_th_all = ds_th["x"], ds_th["y"], ds_th["stable"]
    st_mask = st_th_all >= 0.5
    x_th_stable = x_th_all[st_mask]
    y_th_stable = y_th_all[st_mask]

    tel_pre_train = check_host_load(sibling_active=True)
    use_gpu = tel_pre_train.gpu_allowed

    t_tr0 = time.perf_counter()
    m_coil, met_coil = train_surrogate(
        "wound_coil_1mhz",
        ds_coil["x"],
        ds_coil["y"],
        epochs=epochs,
        use_gpu=use_gpu,
        cpu_threads=workers,
    )
    m_ip_s1, _ = train_surrogate(
        "glass_interposer_rf",
        ds_ip["x"],
        ds_ip["y"],
        epochs=1000,
        use_gpu=use_gpu,
        cpu_threads=workers,
    )
    fp_ip_al = _fingerprint(
        (
            "fasthenry.py",
            "interposer_cap_fem.py",
            "interposer_em.py",
            "opt_interposer.py",
            "surrogate_model.py",
            "surrogate.py",
        ),
        f"ip_al:{fp_ip}:30",
        extra_files=(fasthenry_bin,),
    )
    ds_ip_al, t_ds_ip_al = _load_or_build(
        os.path.join(out_dir, f"ds_interposer_al_{fp_ip_al}.npz"),
        lambda: dict(
            zip(
                ("x", "y"),
                generate_interposer_enrichment(
                    m_ip_s1, n_geoms=30, workers=workers, fasthenry_bin=fasthenry_bin
                ),
            )
        ),
        rebuild_datasets,
    )
    m_ip, met_ip = train_surrogate(
        "glass_interposer_rf",
        ds_ip["x"],
        ds_ip["y"],
        epochs=epochs,
        use_gpu=use_gpu,
        cpu_threads=workers,
        extra_train_x=ds_ip_al["x"],
        extra_train_y=ds_ip_al["y"],
    )
    m_th, met_th = train_surrogate(
        "thermal_stack",
        x_th_stable,
        y_th_stable,
        epochs=epochs,
        use_gpu=use_gpu,
        cpu_threads=workers,
    )
    clf_th, met_clf = train_stability_classifier(
        x_th_all, st_th_all, epochs=800, cpu_threads=workers
    )
    train_s = time.perf_counter() - t_tr0

    torch.save(m_coil.state_dict(), os.path.join(out_dir, "surrogate_coil.pt"))
    torch.save(m_ip.state_dict(), os.path.join(out_dir, "surrogate_interposer.pt"))
    torch.save(m_th.state_dict(), os.path.join(out_dir, "surrogate_thermal.pt"))
    torch.save(clf_th.state_dict(), os.path.join(out_dir, "stability_clf_thermal.pt"))

    opt_coil = optimize_wound_coils(m_coil, n_candidates=12000)
    opt_ip = optimize_interposer_spirals(
        m_ip, n_candidates=12000, workers=workers, fasthenry_bin=fasthenry_bin
    )

    ref_rf = opt_ip["top5_verified"][1]
    rd = ref_rf["design"]
    coupled_rf_design = InterposerCoilDesign(
        outer_diam_um=float(rd["outer_diam_um"]),
        trace_w_um=float(rd["trace_w_um"]),
        space_um=float(rd["space_um"]),
        turns=float(rd["turns"]),
        cu_thick_um=float(rd["cu_thick_um"]),
        glass_thick_um=float(rd["glass_thick_um"]),
        underpass_gap_um=float(rd["underpass_gap_um"]),
        tsv_diam_um=40.0,
        freq_hz=float(rd["freq_ghz"]) * 1.0e9,
        substrate="glass",
    )
    coupled_rf_q = float(ref_rf["exact_pde"]["q_factor"])
    opt_th = optimize_thermal_stacks(
        m_th,
        clf_th,
        coupled_rf_design=coupled_rf_design,
        coupled_rf_q_25c=coupled_rf_q,
        n_candidates=12000,
        fasthenry_bin=fasthenry_bin,
    )

    coil_mesh_err = float(coil_val["coil_mesh_convergence"]["max_mesh_err_pct"])
    rf_mesh_err = float(rf_mesh_val["max_mesh_err_pct"])
    th_mesh_err = float(th_val["thermal_mesh_convergence"]["max_mesh_err_pct"])

    interface_b = build_resonator_export(
        opt_coil,
        opt_ip,
        opt_th,
        coil_mesh_err_pct=coil_mesh_err,
        rf_mesh_err_pct=rf_mesh_err,
        thermal_mesh_err_pct=th_mesh_err,
    )
    interface_b_path = write_resonator_export(
        interface_b, os.path.join(out_dir, "em3d_resonator_v1.json")
    )

    tel_end = check_host_load(sibling_active=True)
    report = {
        "cache_fingerprints": {
            "coil": fp_coil,
            "interposer": fp_ip,
            "interposer_active_learning": fp_ip_al,
            "thermal": fp_th,
            "surrogate": fp_surrogate,
            "fasthenry_bin": fp_fh_bin,
        },
        "host_telemetry": {
            "start": tel_start.to_dict(),
            "pre_train": tel_pre_train.to_dict(),
            "end": tel_end.to_dict(),
            "workers_used": workers,
            "gpu_used": use_gpu,
        },
        "timings_s": {
            "validations": round(val_s, 3),
            "dataset_coil": round(t_ds_coil, 3),
            "dataset_interposer": round(t_ds_ip, 3),
            "dataset_interposer_active_learning": round(t_ds_ip_al, 3),
            "dataset_thermal": round(t_ds_th, 3),
            "surrogate_training": round(train_s, 3),
        },
        "dataset_sizes": {
            "coil": int(ds_coil["x"].shape[0]),
            "interposer_base": int(ds_ip["x"].shape[0]),
            "interposer_active_enrichment": int(ds_ip_al["x"].shape[0]),
            "thermal_total": int(x_th_all.shape[0]),
            "thermal_stable": int(x_th_stable.shape[0]),
            "thermal_runaway": int(x_th_all.shape[0] - x_th_stable.shape[0]),
        },
        "validations": {
            "coil_datasheets": coil_val,
            "rf_mesh_convergence": rf_mesh_val,
            "interposer_glass_vs_silicon": ip_cmp,
            "htree_3d_shield": htree_val,
            "thermal_1d_and_sensitivity": th_val,
        },
        "surrogates": {
            "wound_coil_1mhz": asdict(met_coil),
            "glass_interposer_rf": asdict(met_ip),
            "thermal_stack": asdict(met_th),
            "thermal_stability_classifier": asdict(met_clf),
        },
        "optimization": {
            "wound_coil_1mhz": opt_coil,
            "glass_interposer_rf": opt_ip,
            "thermal_stack": opt_th,
        },
        "interface_b_export": {
            "schema_version": interface_b["schema_version"],
            "path": interface_b_path,
            "entry_count": len(interface_b["entries"]),
        },
    }
    report_path = os.path.join(out_dir, "engine2_report.json")
    with open(report_path, "w", encoding="utf-8") as fh:
        json.dump(report, fh, indent=2, allow_nan=False)
        fh.write("\n")
    return report


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--out-dir", default="/tmp/sim-engine2-3dem/runs")
    parser.add_argument("--fasthenry-bin", default=DEFAULT_FASTHENRY_BIN)
    parser.add_argument("--rebuild", action="store_true")
    parser.add_argument("--n-coil", type=int, default=640)
    parser.add_argument("--n-interposer-geoms", type=int, default=85)
    parser.add_argument("--n-thermal", type=int, default=440)
    parser.add_argument("--epochs", type=int, default=1500)
    parser.add_argument("--workers", type=int, default=3)
    args = parser.parse_args()
    rep = run_engine2_pipeline(
        out_dir=args.out_dir,
        fasthenry_bin=args.fasthenry_bin,
        rebuild_datasets=args.rebuild,
        n_coil=args.n_coil,
        n_interposer_geoms=args.n_interposer_geoms,
        n_thermal=args.n_thermal,
        epochs=args.epochs,
        max_workers=args.workers,
    )
    summary = {
        "interface_b": rep["interface_b_export"],
        "dataset_sizes": rep["dataset_sizes"],
        "timings_s": rep["timings_s"],
        "mesh_err_pct": {
            "coil": rep["validations"]["coil_datasheets"]["coil_mesh_convergence"][
                "max_mesh_err_pct"
            ],
            "rf": rep["validations"]["rf_mesh_convergence"]["max_mesh_err_pct"],
            "thermal": rep["validations"]["thermal_1d_and_sensitivity"][
                "thermal_mesh_convergence"
            ]["max_mesh_err_pct"],
        },
        "top5_max_signoff_err_pct": {
            "coil": rep["optimization"]["wound_coil_1mhz"]["max_top5_signoff_err_pct"],
            "interposer": rep["optimization"]["glass_interposer_rf"][
                "max_top5_signoff_err_pct"
            ],
            "thermal": rep["optimization"]["thermal_stack"]["max_top5_signoff_err_pct"],
        },
        "stability_clf_test_acc_pct": rep["surrogates"]["thermal_stability_classifier"][
            "test_accuracy_pct"
        ],
    }
    print(json.dumps(summary, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
