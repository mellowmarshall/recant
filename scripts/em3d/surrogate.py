from __future__ import annotations

from dataclasses import dataclass

import numpy as np
import torch
import torch.nn as nn

from .surrogate_model import EnsembleSurrogate, PhysicsResidualSurrogate


@dataclass(frozen=True)
class SurrogateMetrics:
    domain: str
    device: str
    n_train: int
    n_val: int
    n_test: int
    epochs: int
    test_mape_pct: dict[str, float]
    test_p95_pct: dict[str, float]
    test_max_pct: dict[str, float]


def _rel_err_stats(pred: np.ndarray, truth: np.ndarray) -> tuple[float, float, float]:
    err = np.abs(pred - truth) / np.maximum(np.abs(truth), 1.0e-9) * 100.0
    return float(np.mean(err)), float(np.percentile(err, 95)), float(np.max(err))


def _train_single_member(
    domain: str,
    x_tr_np: np.ndarray,
    y_tr_np: np.ndarray,
    x_va_np: np.ndarray,
    y_va_np: np.ndarray,
    epochs: int,
    seed: int,
    device: torch.device,
) -> PhysicsResidualSurrogate:
    torch.manual_seed(seed)
    model = PhysicsResidualSurrogate(
        domain=domain,
        in_dim=x_tr_np.shape[1],
        core_out_dim=4,
        x_mean=np.mean(x_tr_np, axis=0),
        x_std=np.std(x_tr_np, axis=0),
        width=128,
        blocks=3,
    ).to(device)

    x_tr = torch.tensor(x_tr_np, dtype=torch.float32, device=device)
    y_tr = torch.tensor(y_tr_np, dtype=torch.float32, device=device)
    x_va = torch.tensor(x_va_np, dtype=torch.float32, device=device)
    y_va_t = torch.tensor(y_va_np, dtype=torch.float32, device=device)

    opt = torch.optim.AdamW(model.parameters(), lr=2.8e-3, weight_decay=2.0e-4)
    sched = torch.optim.lr_scheduler.CosineAnnealingLR(
        opt, T_max=epochs, eta_min=8.0e-5
    )
    loss_fn = nn.SmoothL1Loss(beta=0.015)

    best_loss = 1.0e18
    best_state: dict[str, torch.Tensor] | None = None
    log_y_core_tr = torch.log(torch.clamp(y_tr[:, :4], min=1.0e-9))
    log_y_core_va = torch.log(torch.clamp(y_va_t[:, :4], min=1.0e-9))

    for ep in range(epochs):
        model.train()
        opt.zero_grad()
        out = model(x_tr)
        log_pred_core = torch.log(torch.clamp(out["core"], min=1.0e-9))
        loss = loss_fn(log_pred_core, log_y_core_tr)
        if domain == "wound_coil_1mhz":
            loss = loss + 1.2 * loss_fn(
                torch.log(out["r_ac_cu_ohm"]),
                torch.log(torch.clamp(y_tr[:, 1], min=1.0e-6)),
            )
            loss = loss + 1.2 * loss_fn(
                torch.log(out["c_par_pf"]),
                torch.log(torch.clamp(y_tr[:, 3], min=1.0e-6)),
            )
            loss = loss + 0.9 * loss_fn(
                torch.log(out["r_total_ohm"]),
                torch.log(torch.clamp(y_tr[:, 4], min=1.0e-6)),
            )
            loss = loss + 0.9 * loss_fn(
                torch.log(out["q_eff"]), torch.log(torch.clamp(y_tr[:, 5], min=1.0e-6))
            )
            loss = loss + 1.0 * loss_fn(
                torch.log(out["srf_mhz"]),
                torch.log(torch.clamp(y_tr[:, 6], min=1.0e-6)),
            )
        elif domain == "glass_interposer_rf":
            loss = loss + 1.0 * loss_fn(
                torch.log(out["q_factor"]),
                torch.log(torch.clamp(y_tr[:, 6], min=1.0e-6)),
            )
            loss = loss + 0.5 * loss_fn(
                torch.log(out["srf_ghz"]),
                torch.log(torch.clamp(y_tr[:, 7], min=1.0e-6)),
            )
        else:
            loss = loss + 0.8 * loss_fn(
                torch.log(out["max_dt_k"]),
                torch.log(torch.clamp(y_tr[:, 4], min=1.0e-6)),
            )
            loss = loss + 0.8 * loss_fn(
                torch.log(out["tier_detune_spread_ppm"]),
                torch.log(torch.clamp(y_tr[:, 5], min=1.0e-6)),
            )
        loss.backward()
        nn.utils.clip_grad_norm_(model.parameters(), 2.0)
        opt.step()
        sched.step()

        if (ep + 1) % 25 == 0 or ep == epochs - 1:
            model.eval()
            with torch.no_grad():
                vo = model(x_va)
                vloss = float(
                    loss_fn(
                        torch.log(torch.clamp(vo["core"], min=1.0e-9)), log_y_core_va
                    ).item()
                )
                if vloss < best_loss:
                    best_loss = vloss
                    best_state = {
                        k: v.detach().cpu().clone()
                        for k, v in model.state_dict().items()
                    }

    if best_state is not None:
        model.load_state_dict(best_state)
    model.eval()
    return model


def _split_indices(
    domain: str, x_all: np.ndarray, seed: int
) -> tuple[np.ndarray, np.ndarray, np.ndarray]:
    rng = np.random.default_rng(seed)
    n = x_all.shape[0]
    if domain == "glass_interposer_rf":
        keys = [tuple(np.round(row[:7], 3).tolist()) for row in x_all]
        uniq = list(dict.fromkeys(keys))
        perm_g = rng.permutation(len(uniq))
        n_te_g = max(8, int(round(0.15 * len(uniq))))
        n_va_g = max(8, int(round(0.15 * len(uniq))))
        te_set = {uniq[i] for i in perm_g[:n_te_g]}
        va_set = {uniq[i] for i in perm_g[n_te_g : n_te_g + n_va_g]}
        test_idx = np.asarray(
            [i for i, k in enumerate(keys) if k in te_set], dtype=np.int64
        )
        val_idx = np.asarray(
            [i for i, k in enumerate(keys) if k in va_set], dtype=np.int64
        )
        tr_idx = np.asarray(
            [i for i, k in enumerate(keys) if (k not in te_set and k not in va_set)],
            dtype=np.int64,
        )
        return tr_idx, val_idx, test_idx
    perm = rng.permutation(n)
    n_test = max(30, int(round(0.15 * n)))
    n_val = max(30, int(round(0.15 * n)))
    return perm[n_test + n_val :], perm[n_test : n_test + n_val], perm[:n_test]


def train_surrogate(
    domain: str,
    x_all: np.ndarray,
    y_all: np.ndarray,
    epochs: int = 1500,
    seed: int = 42,
    use_gpu: bool = False,
    cpu_threads: int = 3,
    ensemble_size: int = 4,
    extra_train_x: np.ndarray | None = None,
    extra_train_y: np.ndarray | None = None,
) -> tuple[EnsembleSurrogate, SurrogateMetrics]:
    np.random.seed(seed)
    device = torch.device("cuda" if (use_gpu and torch.cuda.is_available()) else "cpu")
    if device.type == "cpu":
        torch.set_num_threads(max(1, cpu_threads))

    tr_idx, val_idx, test_idx = _split_indices(domain, x_all, seed)
    x_tr_np, y_tr_np = x_all[tr_idx], y_all[tr_idx]
    if (
        extra_train_x is not None
        and extra_train_y is not None
        and extra_train_x.shape[0] > 0
    ):
        x_tr_np = np.concatenate([x_tr_np, extra_train_x], axis=0)
        y_tr_np = np.concatenate([y_tr_np, extra_train_y], axis=0)
    x_va_np, y_va_np = x_all[val_idx], y_all[val_idx]
    x_te_np, y_te_np = x_all[test_idx], y_all[test_idx]

    members = [
        _train_single_member(
            domain, x_tr_np, y_tr_np, x_va_np, y_va_np, epochs, seed + 17 * k, device
        )
        for k in range(max(1, ensemble_size))
    ]
    model = EnsembleSurrogate(members).to(device)
    model.eval()

    x_te = torch.tensor(x_te_np, dtype=torch.float32, device=device)
    with torch.no_grad():
        to = model(x_te)

    if domain == "wound_coil_1mhz":
        pairs = [
            ("l_uh", to["l_uh"].cpu().numpy(), y_te_np[:, 0]),
            ("r_ac_cu_ohm", to["r_ac_cu_ohm"].cpu().numpy(), y_te_np[:, 1]),
            ("r_total_ohm", to["r_total_ohm"].cpu().numpy(), y_te_np[:, 4]),
            ("c_par_pf", to["c_par_pf"].cpu().numpy(), y_te_np[:, 3]),
            ("q_eff", to["q_eff"].cpu().numpy(), y_te_np[:, 5]),
            ("srf_mhz", to["srf_mhz"].cpu().numpy(), y_te_np[:, 6]),
        ]
    elif domain == "glass_interposer_rf":
        pairs = [
            ("l_peec_nh", to["l_peec_nh"].cpu().numpy(), y_te_np[:, 0]),
            ("r_peec_ohm", to["r_peec_ohm"].cpu().numpy(), y_te_np[:, 1]),
            ("l_eff_nh", to["l_eff_nh"].cpu().numpy(), y_te_np[:, 4]),
            ("r_eff_ohm", to["r_eff_ohm"].cpu().numpy(), y_te_np[:, 5]),
            ("q_factor", to["q_factor"].cpu().numpy(), y_te_np[:, 6]),
            ("srf_ghz", to["srf_ghz"].cpu().numpy(), y_te_np[:, 7]),
        ]
    else:
        pairs = [
            ("tier0_mean_dt_k", to["tier0_mean_dt_k"].cpu().numpy(), y_te_np[:, 0]),
            (
                "vertical_grad_dt_k",
                to["vertical_grad_dt_k"].cpu().numpy(),
                y_te_np[:, 1],
            ),
            ("max_dt_k", to["max_dt_k"].cpu().numpy(), y_te_np[:, 4]),
            (
                "tier_detune_spread_ppm",
                to["tier_detune_spread_ppm"].cpu().numpy(),
                y_te_np[:, 5],
            ),
            ("q_eff_min", to["q_eff_min"].cpu().numpy(), y_te_np[:, 6]),
        ]

    mape: dict[str, float] = {}
    p95: dict[str, float] = {}
    mx: dict[str, float] = {}
    for name, pr, tr in pairs:
        m, p, x_err = _rel_err_stats(pr, tr)
        mape[name] = round(m, 3)
        p95[name] = round(p, 3)
        mx[name] = round(x_err, 3)

    return model, SurrogateMetrics(
        domain=domain,
        device=device.type,
        n_train=int(x_tr_np.shape[0]),
        n_val=int(x_va_np.shape[0]),
        n_test=int(x_te_np.shape[0]),
        epochs=epochs,
        test_mape_pct=mape,
        test_p95_pct=p95,
        test_max_pct=mx,
    )
