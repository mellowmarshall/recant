from __future__ import annotations

import math

import numpy as np
import torch
import torch.nn as nn

from .coil_catalog import copper_sigma_s_per_m

MU0 = 4.0e-7 * math.pi
EPS0 = 8.8541878128e-12
SIGMA_CU_25C = copper_sigma_s_per_m(25.0)
RHO_CU_25C = 1.0 / SIGMA_CU_25C
TAN_DELTA_WINDING_INS = 0.008


class _ResBlock(nn.Module):
    def __init__(self, width: int) -> None:
        super().__init__()
        self.fc1 = nn.Linear(width, width)
        self.fc2 = nn.Linear(width, width)
        self.act = nn.SiLU()

    def forward(self, x: torch.Tensor) -> torch.Tensor:
        return x + self.fc2(self.act(self.fc1(x)))


class PhysicsResidualSurrogate(nn.Module):
    def __init__(
        self,
        domain: str,
        in_dim: int,
        core_out_dim: int,
        x_mean: np.ndarray,
        x_std: np.ndarray,
        width: int = 128,
        blocks: int = 3,
    ) -> None:
        super().__init__()
        self.domain = domain
        self.register_buffer("x_mean", torch.tensor(x_mean, dtype=torch.float32))
        self.register_buffer(
            "x_std", torch.tensor(np.maximum(x_std, 1.0e-8), dtype=torch.float32)
        )
        extra_dim = (
            (2 + in_dim)
            if domain == "glass_interposer_rf"
            else (2 if domain == "wound_coil_1mhz" else 0)
        )
        self.in_proj = nn.Linear(in_dim + extra_dim, width)
        self.act = nn.SiLU()
        self.blocks = nn.ModuleList([_ResBlock(width) for _ in range(blocks)])
        self.head = nn.Linear(width, core_out_dim)
        nn.init.zeros_(self.head.weight)
        nn.init.zeros_(self.head.bias)

    def _prior(self, x: torch.Tensor) -> torch.Tensor:
        if self.domain == "wound_coil_1mhz":
            turns = x[:, 2]
            gap_m = (x[:, 3] + 0.004) * 1.0e-3
            d_s = x[:, 4] * 1.0e-3
            strands = x[:, 5]
            standoff_m = x[:, 6] * 1.0e-3
            sec = x[:, 7]
            ae = x[:, 8] * 1.0e-6
            le = x[:, 9] * 1.0e-3
            r_bob_in = x[:, 10] * 1.0e-3
            mu_i = x[:, 12]
            tan_d_mui = x[:, 13]
            n_layers = torch.clamp(x[:, 14], min=1.0)
            axial_h = torch.clamp(x[:, 15] * 1.0e-3, min=5.0e-4)

            l_1d_h = MU0 * (turns**2) * ae / (le / mu_i + gap_m)
            l_uh = l_1d_h * 1.0e6
            bundle_d = d_s * torch.sqrt(strands / 0.58) * 1.15
            rad_b = bundle_d + torch.clamp(n_layers - 1.0, min=0.0) * 0.866 * bundle_d
            r_mean = r_bob_in + standoff_m + 0.5 * rad_b
            l_wire = 2.0 * math.pi * r_mean * turns
            r_dc = (RHO_CU_25C * l_wire) / (strands * 0.25 * math.pi * d_s * d_s)
            delta_cu = math.sqrt(2.0 / (2.0 * math.pi * 1.0e6 * MU0 * SIGMA_CU_25C))
            x_s = (0.5 * d_s) / delta_cu
            gr_approx = (x_s**4) / 4.0
            h2_scale = (turns * turns) / (3.0 * axial_h * axial_h)
            r_prox = (
                (4.0 * math.pi * RHO_CU_25C * gr_approx) * strands * l_wire * h2_scale
            )
            r_cu_prior = r_dc * (1.0 + (x_s**4) / 48.0) + 0.35 * r_prox
            mu_eff = (l_1d_h * le) / (MU0 * (turns**2) * ae)
            omega = 2.0 * math.pi * 1.0e6
            r_core = omega * l_1d_h * mu_eff * tan_d_mui
            t_ins = torch.clamp(
                2.0 * torch.clamp(0.08 * bundle_d, min=6.0e-6), min=1.0e-6
            )
            c_tt = EPS0 * 3.2 * (2.0 * math.pi * r_mean) * (bundle_d / t_ins) * 0.42
            c_ll = c_tt * (turns / (n_layers * sec)) * 0.65
            c_turn = (
                4.0
                * torch.clamp(n_layers - 1.0, min=0.0)
                / (3.0 * n_layers * n_layers * sec)
            ) * c_ll + c_tt / torch.clamp(turns - 1.0, min=1.0)
            c_core = (
                0.30
                * EPS0
                * 3.0
                * (2.0 * math.pi * r_mean)
                * axial_h
                / (torch.clamp(0.8e-3 + standoff_m, min=5.0e-4) * sec * n_layers)
            )
            c_p_pf = (c_turn + c_core) * 1.0e12
            return torch.stack(
                [
                    l_uh,
                    torch.clamp(r_cu_prior, min=1.0e-5),
                    torch.clamp(r_core, min=1.0e-5),
                    torch.clamp(c_p_pf, min=0.2),
                ],
                dim=-1,
            )

        if self.domain == "glass_interposer_rf":
            od = x[:, 0] * 1.0e-6
            tw = x[:, 1] * 1.0e-6
            sp = x[:, 2] * 1.0e-6
            turns = x[:, 3]
            cu_t = x[:, 4] * 1.0e-6
            gl_t = x[:, 5] * 1.0e-6
            ug = x[:, 6] * 1.0e-6
            f_hz = x[:, 7] * 1.0e9

            id_m = torch.clamp(od - 2.0 * turns * (tw + sp), min=1.0e-4)
            d_avg = 0.5 * (od + id_m)
            rho = torch.clamp((od - id_m) / (od + id_m), min=0.03, max=0.95)
            gnd_img = 1.0 - 0.32 * torch.exp(
                -2.2 * gl_t / torch.clamp(d_avg, min=1.0e-4)
            )
            l_nh = (
                0.5
                * 2.25
                * MU0
                * (turns**2)
                * d_avg
                * (torch.log(2.29 / rho) + 0.19 * rho * rho)
                * gnd_img
            ) * 1.0e9
            total_len = 8.0 * 0.5 * d_avg * math.tan(math.pi / 8.0) * 2.0 * turns
            delta = torch.sqrt(2.0 / (2.0 * math.pi * f_hz * MU0 * SIGMA_CU_25C))
            t_eff = torch.minimum(
                cu_t, 2.0 * delta * (1.0 - torch.exp(-cu_t / (2.0 * delta)))
            )
            r_ac = (
                total_len / (SIGMA_CU_25C * tw * torch.clamp(t_eff, min=1.0e-7))
            ) * 1.28
            c_sub_ff = (EPS0 * 5.1 * (tw / gl_t + 1.45) * total_len) * 1.0e15
            c_s_ff = (
                turns * EPS0 * 5.1 * (tw * tw / ug) * 1.35
                + EPS0 * 2.7 * (cu_t / sp) * (total_len / (turns * turns))
            ) * 1.0e15
            return torch.stack(
                [
                    torch.clamp(l_nh, min=0.1),
                    torch.clamp(r_ac, min=1.0e-3),
                    torch.clamp(c_sub_ff, min=1.0),
                    torch.clamp(c_s_ff, min=0.5),
                ],
                dim=-1,
            )

        tiers = x[:, 0]
        si_t = x[:, 1] * 1.0e-6
        bd_t = x[:, 2] * 1.0e-6
        tsv_f = x[:, 3]
        p_circ = x[:, 4]
        p_act = x[:, 5]
        q_ref = x[:, 6]
        hot = x[:, 7]
        h_sink = x[:, 8]

        area = 1.0e-4
        k_cu_eff = 1.0 / (1.0 / 385.0 + 1.5e-8 / bd_t)
        k_bd_z = (1.0 - tsv_f) * 1.30 + tsv_f * k_cu_eff
        r_sink = 1.0 / (h_sink * area) + 150.0e-6 / (385.0 * area)
        r_layer = si_t / (135.0 * area) + bd_t / (k_bd_z * area)
        p_tier = p_circ * (1.0 - torch.exp(-2.0 * math.pi / q_ref)) + p_act + 0.14
        p_tot = tiers * p_tier
        dt0 = p_tot * r_sink + 0.5 * p_tot * (si_t / (135.0 * area))
        dt_grad = 0.5 * tiers * (tiers - 1.0) * p_tier * r_layer
        dt_lat = torch.clamp(hot - 1.0, min=0.05) * 0.42 * (dt0 + 0.65 * dt_grad)
        return torch.stack(
            [
                torch.clamp(dt0, min=0.05),
                torch.clamp(dt_grad, min=0.02),
                torch.clamp(dt_lat, min=0.02),
                torch.clamp(p_tot, min=0.2),
            ],
            dim=-1,
        )

    def predict_core(self, x: torch.Tensor) -> torch.Tensor:
        xn = (x - self.x_mean) / self.x_std
        if self.domain == "glass_interposer_rf":
            ang = 2.0 * math.pi * x[:, 3:4]
            lx = torch.log(torch.clamp(x, min=1.0e-6)) - torch.log(
                torch.clamp(self.x_mean, min=1.0e-6)
            )
            xn = torch.cat([xn, lx, torch.cos(ang), torch.sin(ang)], dim=-1)
        elif self.domain == "wound_coil_1mhz":
            bd_mm = x[:, 4] * torch.sqrt(x[:, 5] / 0.58) * 1.15
            sec_h = x[:, 11] / torch.clamp(x[:, 7], min=1.0)
            tpl_s = torch.clamp(
                torch.floor(sec_h / torch.clamp(bd_mm, min=1.0e-3)), min=1.0
            )
            tps = torch.ceil(x[:, 2] / torch.clamp(x[:, 7], min=1.0))
            n_lay = torch.clamp(x[:, 14], min=1.0)
            top_fill = torch.clamp(
                (tps - (n_lay - 1.0) * tpl_s) / tpl_s, min=0.05, max=1.0
            )
            xn = torch.cat(
                [xn, top_fill.unsqueeze(-1), (tpl_s / 20.0).unsqueeze(-1)], dim=-1
            )
        h = self.act(self.in_proj(xn))
        for blk in self.blocks:
            h = blk(h)
        delta = torch.clamp(self.head(h), min=-3.0, max=3.0)
        return self._prior(x) * torch.exp(delta)

    def forward(self, x: torch.Tensor) -> dict[str, torch.Tensor]:
        return self.derive_outputs(x, self.predict_core(x))

    def derive_outputs(
        self, x: torch.Tensor, core: torch.Tensor
    ) -> dict[str, torch.Tensor]:
        if self.domain == "wound_coil_1mhz":
            l_uh, r_cu, r_core, c_pf = core[:, 0], core[:, 1], core[:, 2], core[:, 3]
            l_h = l_uh * 1.0e-6
            c_f = c_pf * 1.0e-12
            omega = 2.0 * math.pi * 1.0e6
            r_diel = ((omega * l_h) ** 2) * (omega * c_f * TAN_DELTA_WINDING_INS)
            r_tot = r_cu + r_core + r_diel
            damp = torch.clamp(
                1.0 - (r_tot * r_tot * c_f) / torch.clamp(l_h, min=1.0e-15), min=0.05
            )
            srf_mhz = (
                torch.sqrt(damp)
                / (2.0 * math.pi * torch.sqrt(torch.clamp(l_h * c_f, min=1.0e-24)))
            ) * 1.0e-6
            f_rat2 = (1.0 / torch.clamp(srf_mhz, min=1.05)) ** 2
            q_eff = torch.clamp((omega * l_h / r_tot) * (1.0 - f_rat2), min=0.1)
            return {
                "core": core,
                "l_uh": l_uh,
                "r_ac_cu_ohm": r_cu,
                "r_core_ohm": r_core,
                "r_total_ohm": r_tot,
                "c_par_pf": c_pf,
                "srf_mhz": srf_mhz,
                "q_eff": q_eff,
            }

        if self.domain == "glass_interposer_rf":
            l_nh, r_peec, c_sub_ff, c_s_ff = (
                core[:, 0],
                core[:, 1],
                core[:, 2],
                core[:, 3],
            )
            f_hz = x[:, 7] * 1.0e9
            omega = 2.0 * math.pi * f_hz
            l_h = l_nh * 1.0e-9
            c_sub_port = 0.5 * c_sub_ff * 1.0e-15
            c_s = c_s_ff * 1.0e-15
            denom_z = r_peec * r_peec + (omega * l_h) ** 2
            g_in = r_peec / denom_z + omega * c_sub_port * 0.0030
            b_in = -(omega * l_h) / denom_z + omega * (c_s + c_sub_port)
            y_mag2 = torch.clamp(g_in * g_in + b_in * b_in, min=1.0e-24)
            r_eff = g_in / y_mag2
            x_eff = -b_in / y_mag2
            l_eff_nh = (x_eff / omega) * 1.0e9
            q_val = torch.clamp(x_eff / torch.clamp(r_eff, min=1.0e-9), min=0.1)
            c_par = c_s + c_sub_port
            damp = torch.clamp(
                1.0 - (r_peec * r_peec * c_par) / torch.clamp(l_h, min=1.0e-18),
                min=0.05,
            )
            srf_ghz = (
                torch.sqrt(damp)
                / (2.0 * math.pi * torch.sqrt(torch.clamp(l_h * c_par, min=1.0e-30)))
            ) * 1.0e-9
            return {
                "core": core,
                "l_peec_nh": l_nh,
                "r_peec_ohm": r_peec,
                "l_eff_nh": l_eff_nh,
                "r_eff_ohm": r_eff,
                "c_par_ff": c_par * 1.0e15,
                "q_factor": q_val,
                "srf_ghz": srf_ghz,
            }

        dt0, dt_grad, dt_lat, p_tot = core[:, 0], core[:, 1], core[:, 2], core[:, 3]
        q_ref = x[:, 6]
        dt_top_mean = dt0 + dt_grad
        max_dt = dt_top_mean + dt_lat
        cu_bot = 1.0 + 0.00393 * dt0
        cu_top = 1.0 + 0.00393 * dt_top_mean
        q_bot = q_ref / torch.clamp(cu_bot, min=0.5)
        q_top = q_ref / torch.clamp(cu_top, min=0.5)
        alpha_sum = 16.5 + (0.45 * 15.0 + 0.55 * 220.0 + 2.6)
        det_bot = (
            -0.5 * alpha_sum * dt0
            + (-1.0 / (8.0 * q_bot * q_bot) + 1.0 / (8.0 * q_ref * q_ref)) * 1.0e6
        )
        det_top = (
            -0.5 * alpha_sum * dt_top_mean
            + (-1.0 / (8.0 * q_top * q_top) + 1.0 / (8.0 * q_ref * q_ref)) * 1.0e6
        )
        detune_spread = torch.clamp(det_bot - det_top, min=1.0e-3)
        max_abs_det = torch.abs(det_top)
        adler_half = (0.08 / (2.0 * torch.clamp(q_top, min=1.0))) * 1.0e6
        lock_rel = adler_half / torch.clamp(0.5 * detune_spread, min=1.0e-6)
        lock_abs = adler_half / torch.clamp(max_abs_det, min=1.0e-6)
        return {
            "core": core,
            "tier0_mean_dt_k": dt0,
            "vertical_grad_dt_k": dt_grad,
            "lateral_spread_dt_k": dt_lat,
            "total_power_w": p_tot,
            "max_dt_k": max_dt,
            "tier_detune_spread_ppm": detune_spread,
            "q_eff_min": q_top,
            "lock_margin_rel": lock_rel,
            "lock_margin_abs": lock_abs,
        }


class EnsembleSurrogate(nn.Module):
    def __init__(self, members: list[PhysicsResidualSurrogate]) -> None:
        super().__init__()
        self.members = nn.ModuleList(members)
        self.domain = members[0].domain

    def forward(self, x: torch.Tensor) -> dict[str, torch.Tensor]:
        cores = torch.stack(
            [
                torch.log(torch.clamp(m.predict_core(x), min=1.0e-9))
                for m in self.members
            ],
            dim=0,
        )
        core_mean = torch.exp(torch.mean(cores, dim=0))
        return self.members[0].derive_outputs(x, core_mean)

    def predict_with_uncertainty(
        self, x: torch.Tensor
    ) -> tuple[dict[str, torch.Tensor], torch.Tensor]:
        log_cores = torch.stack(
            [
                torch.log(torch.clamp(m.predict_core(x), min=1.0e-9))
                for m in self.members
            ],
            dim=0,
        )
        core_mean = torch.exp(torch.mean(log_cores, dim=0))
        log_std = torch.mean(torch.std(log_cores, dim=0), dim=-1)
        return self.members[0].derive_outputs(x, core_mean), log_std
