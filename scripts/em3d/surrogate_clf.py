from __future__ import annotations

from dataclasses import dataclass

import numpy as np
import torch
import torch.nn as nn


class ThermalStabilityClassifier(nn.Module):
    def __init__(
        self, in_dim: int, x_mean: np.ndarray, x_std: np.ndarray, width: int = 64
    ) -> None:
        super().__init__()
        self.register_buffer("x_mean", torch.tensor(x_mean, dtype=torch.float32))
        self.register_buffer(
            "x_std", torch.tensor(np.maximum(x_std, 1.0e-8), dtype=torch.float32)
        )
        self.net = nn.Sequential(
            nn.Linear(in_dim, width),
            nn.SiLU(),
            nn.Linear(width, width),
            nn.SiLU(),
            nn.Linear(width, 1),
        )

    def forward(self, x: torch.Tensor) -> torch.Tensor:
        xn = (x - self.x_mean) / self.x_std
        return self.net(xn).squeeze(-1)

    def stable_prob(self, x: torch.Tensor) -> torch.Tensor:
        return torch.sigmoid(self.forward(x))


@dataclass(frozen=True)
class StabilityMetrics:
    n_total: int
    n_stable: int
    n_runaway: int
    n_train: int
    n_val: int
    n_test: int
    test_accuracy_pct: float
    test_runaway_recall_pct: float
    test_false_safe_pct: float
    test_false_safe_at_gate95_pct: float


def train_stability_classifier(
    x_all: np.ndarray,
    y_stable: np.ndarray,
    epochs: int = 800,
    seed: int = 99,
    cpu_threads: int = 3,
) -> tuple[ThermalStabilityClassifier, StabilityMetrics]:
    torch.manual_seed(seed)
    torch.set_num_threads(max(1, cpu_threads))
    n = x_all.shape[0]
    rng = np.random.default_rng(seed)
    perm = rng.permutation(n)
    n_test = max(30, int(round(0.15 * n)))
    n_val = max(30, int(round(0.15 * n)))
    test_idx = perm[:n_test]
    val_idx = perm[n_test : n_test + n_val]
    tr_idx = perm[n_test + n_val :]

    x_tr_np, y_tr_np = x_all[tr_idx], y_stable[tr_idx]
    x_va_np, y_va_np = x_all[val_idx], y_stable[val_idx]
    x_te_np, y_te_np = x_all[test_idx], y_stable[test_idx]

    clf = ThermalStabilityClassifier(
        x_all.shape[1], np.mean(x_tr_np, axis=0), np.std(x_tr_np, axis=0)
    )
    x_tr = torch.tensor(x_tr_np, dtype=torch.float32)
    y_tr = torch.tensor(y_tr_np, dtype=torch.float32)
    x_va = torch.tensor(x_va_np, dtype=torch.float32)
    y_va = torch.tensor(y_va_np, dtype=torch.float32)
    x_te = torch.tensor(x_te_np, dtype=torch.float32)

    n_run_tr = max(1.0, float(np.sum(y_tr_np < 0.5)))
    n_st_tr = max(1.0, float(np.sum(y_tr_np >= 0.5)))
    sample_w = torch.where(
        y_tr < 0.5, torch.tensor(max(1.5, n_st_tr / n_run_tr)), torch.tensor(1.0)
    )

    opt = torch.optim.AdamW(clf.parameters(), lr=4.0e-3, weight_decay=2.0e-4)
    bce = nn.BCEWithLogitsLoss(reduction="none")
    best_loss = 1.0e18
    best_state: dict[str, torch.Tensor] | None = None

    for ep in range(epochs):
        clf.train()
        opt.zero_grad()
        loss = torch.mean(bce(clf(x_tr), y_tr) * sample_w)
        loss.backward()
        opt.step()
        if (ep + 1) % 20 == 0 or ep == epochs - 1:
            clf.eval()
            with torch.no_grad():
                vloss = float(torch.mean(bce(clf(x_va), y_va)).item())
                if vloss < best_loss:
                    best_loss = vloss
                    best_state = {
                        k: v.detach().cpu().clone() for k, v in clf.state_dict().items()
                    }

    if best_state is not None:
        clf.load_state_dict(best_state)
    clf.eval()
    with torch.no_grad():
        p_te = clf.stable_prob(x_te).cpu().numpy()

    pred_safe = p_te >= 0.5
    true_safe = y_te_np >= 0.5
    acc = float(np.mean(pred_safe == true_safe)) * 100.0
    run_mask = ~true_safe
    if np.any(run_mask):
        run_recall = float(np.mean(~pred_safe[run_mask])) * 100.0
        false_safe = float(np.mean(pred_safe[run_mask])) * 100.0
        false_safe_95 = float(np.mean((p_te >= 0.95)[run_mask])) * 100.0
    else:
        run_recall = 100.0
        false_safe = 0.0
        false_safe_95 = 0.0

    return clf, StabilityMetrics(
        n_total=int(n),
        n_stable=int(np.sum(y_stable >= 0.5)),
        n_runaway=int(np.sum(y_stable < 0.5)),
        n_train=len(tr_idx),
        n_val=len(val_idx),
        n_test=len(test_idx),
        test_accuracy_pct=round(acc, 2),
        test_runaway_recall_pct=round(run_recall, 2),
        test_false_safe_pct=round(false_safe, 2),
        test_false_safe_at_gate95_pct=round(false_safe_95, 2),
    )
