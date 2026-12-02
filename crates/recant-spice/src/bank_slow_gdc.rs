//! `G_dc`-aware DC acquisition and exact `C_DC` envelope admittance for the
//! slow sign-LMS loop (issue #1139, #586 Fix C3).
//!
//! Frozen [`crate::bank_settle::GUARDED_070`] and [`crate::bank_slow::Slow`]
//! remain untouched as the comparison control. On 4-way rotated 2LAL `SymTree`
//! silicon, simultaneous conduction of activation and helper-clamp NMOS near
//! `θ = ±135°` creates a physical DC conductance `G_dc ≈ 0.88–0.95 mS` to
//! ground on a rail whose true DC capacitance is
//! `C_DC = C_0 + C_REF + Σ C_m` (`≈ 57.03 pF` trapped vs `40.37 pF` static).
//! Over an `M`-cycle update interval (`T = 1 / f`), the exact DC step response
//! is `H_dc(M, G_dc) = (1 − exp(−M T G_dc / C_DC)) / G_dc`, with smooth limit
//! `M T / C_DC` as `G_dc → 0`. In the resistive regime (`τ_dc < M`), the rail
//! settles statically within one update interval, so the DC proportional kick
//! is disabled (`p_dc = 0`) to prevent limit-cycling while keeping normal
//! harmonic damping unchanged.

use crate::bank::{C_REF, Cx, Design};
use crate::bank_cosim::Drive;
use crate::bank_lock::WAVE_MARGIN;
use crate::bank_relock::Law;
use crate::bank_slow::{Acc, Slow, State};
use crate::bank_slow_run::Case;

/// Exact DC capacitance of rail design `d`, F: static bank capacitance
/// `d.c0()`, reference rail load [`C_REF`], and every resonator's motional
/// capacitance `Σ C_m` (all parallel at DC).
pub fn c_dc(d: &Design) -> f64 {
    let cm: f64 = d.res.iter().map(|r| r.cm).sum();
    d.c0() + C_REF + cm
}

/// Legacy static-only DC capacitance `d.c0() + C_REF` used by frozen
/// [`crate::bank_loop::envelope`], F.
pub fn c_dc_static(d: &Design) -> f64 {
    d.c0() + C_REF
}

/// Ratio of exact [`c_dc`] to legacy [`c_dc_static`].
pub fn c_dc_ratio(d: &Design) -> f64 {
    c_dc(d) / c_dc_static(d)
}

/// Exact capacitive (`G_dc = 0`) DC envelope admittance `C_DC / T`, S.
pub fn k0_exact(d: &Design) -> f64 {
    c_dc(d) * d.pick.f
}

/// DC rail RC time constant `τ_dc = C_DC / G_dc`, s (`∞` when `g_dc <= 0`).
pub fn tau_dc_seconds(d: &Design, g_dc: f64) -> f64 {
    if g_dc <= 0.0 {
        f64::INFINITY
    } else {
        c_dc(d) / g_dc
    }
}

/// DC rail RC time constant in clock cycles, `τ_dc / T = C_DC f / G_dc`
/// (`∞` when `g_dc <= 0`).
pub fn tau_dc_cycles(d: &Design, g_dc: f64) -> f64 {
    if g_dc <= 0.0 {
        f64::INFINITY
    } else {
        c_dc(d) * d.pick.f / g_dc
    }
}

/// Exact `M`-cycle DC step response `H_dc(M, G_dc) = ΔV_dc(M T) / ΔI_dc`, Ω.
///
/// Equals `(1 − exp(−M T G_dc / C_DC)) / G_dc` for `g_dc > 0` (evaluated via
/// `-(-x).exp_m1() / g_dc` to eliminate cancellation as `g_dc → 0+`), and
/// exactly `M T / C_DC` for `g_dc <= 0`.
pub fn h_dc(d: &Design, m: usize, g_dc: f64) -> f64 {
    let c = c_dc(d);
    let t_m = m as f64 / d.pick.f;
    if g_dc <= 0.0 {
        return t_m / c;
    }
    let x = t_m * g_dc / c;
    -(-x).exp_m1() / g_dc
}

/// Configuration for the `G_dc`-aware DC acquisition channel (Fix C3).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GdcConfig {
    /// Physical DC conductance to ground of the rail, S (`0.0`: pure
    /// capacitive limit).
    pub g_dc: f64,
    /// Optional explicit override for the DC proportional step (in integral
    /// steps). `None` selects `0.0` in the resistive regime (`τ_dc < M`) and
    /// `slow.p` in the capacitive regime (`τ_dc >= M`).
    pub p_dc_override: Option<f64>,
}

impl GdcConfig {
    /// `G_dc`-aware configuration with automatic resistive/capacitive `p_dc`.
    pub const fn new(g_dc: f64) -> Self {
        Self {
            g_dc,
            p_dc_override: None,
        }
    }

    /// Pure capacitive limit (`G_dc = 0`) using exact `C_DC` and normal `p`.
    pub const fn capacitive() -> Self {
        Self::new(0.0)
    }

    /// Configuration with an explicit `p_dc` override (used by the resistive
    /// proportional limit-cycle mutant).
    pub const fn with_p_dc(g_dc: f64, p_dc: f64) -> Self {
        Self {
            g_dc,
            p_dc_override: Some(p_dc),
        }
    }

    /// Whether the rail sits in the resistive DC regime (`τ_dc < M`).
    pub fn is_resistive(&self, d: &Design, s: &Slow) -> bool {
        tau_dc_cycles(d, self.g_dc) < s.m as f64
    }

    /// Active DC proportional step (in integral steps).
    pub fn p_dc(&self, d: &Design, s: &Slow) -> f64 {
        match self.p_dc_override {
            Some(p) => p,
            None if self.is_resistive(d, s) => 0.0,
            None => s.p,
        }
    }

    /// Exact `G_dc`-aware DC integral step `d0_gdc`, A.
    pub fn d0(&self, d: &Design, s: &Slow) -> f64 {
        s.step * WAVE_MARGIN * d.pick.vdd / h_dc(d, s.m, self.g_dc)
    }

    /// Drive steps `(d0_gdc, dh)` combining exact DC sizing with `law`'s
    /// harmonic steps.
    pub fn steps(&self, s: &Slow, law: &Law, d: &Design, tau: f64, c: &Case) -> (f64, Vec<Cx>) {
        let (_, dh) = law.steps(s, d, tau, c);
        (self.d0(d, s), dh)
    }

    /// Sign-LMS drive update using `p_dc` on the DC channel while preserving
    /// [`Slow::update_by`] bit-for-bit on every harmonic channel.
    pub fn update_by(
        &self,
        d: &Design,
        s: &Slow,
        st: &mut State,
        acc: &Acc,
        steps: &(f64, Vec<Cx>),
    ) -> Drive {
        let p_dc = self.p_dc(d, s);
        let mut out = s.update_by(st, acc, steps);
        let s0 = acc.dc.signum() as f64;
        out.dc = st.i.dc + steps.0 * p_dc * s0;
        out
    }
}

/// Selector comparing the frozen `GUARDED_070` baseline against `G_dc`-aware
/// Fix C3 on the same plant and seed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DcController {
    /// Frozen `GUARDED_070` (`Slow::deltas` / `Slow::update_by` untouched).
    Frozen,
    /// `G_dc`-aware Fix C3 DC acquisition controller.
    Gdc(GdcConfig),
}

impl DcController {
    /// Short label for tables.
    pub fn label(&self) -> String {
        match self {
            DcController::Frozen => "Frozen GUARDED_070".into(),
            DcController::Gdc(cfg) => match cfg.p_dc_override {
                Some(p) => format!("Fix C3 (G_dc={:.3} mS, p_dc={p:.1})", cfg.g_dc * 1e3),
                None if cfg.g_dc <= 0.0 => "Fix C3 (G_dc=0, C_DC exact)".into(),
                None => format!("Fix C3 (G_dc={:.3} mS, p_dc=0)", cfg.g_dc * 1e3),
            },
        }
    }

    /// Drive steps `(d0, dh)` for this controller.
    pub fn steps(&self, s: &Slow, law: &Law, d: &Design, tau: f64, c: &Case) -> (f64, Vec<Cx>) {
        match self {
            DcController::Frozen => law.steps(s, d, tau, c),
            DcController::Gdc(cfg) => cfg.steps(s, law, d, tau, c),
        }
    }

    /// Drive update for this controller.
    pub fn update_by(
        &self,
        d: &Design,
        s: &Slow,
        st: &mut State,
        acc: &Acc,
        steps: &(f64, Vec<Cx>),
    ) -> Drive {
        match self {
            DcController::Frozen => s.update_by(st, acc, steps),
            DcController::Gdc(cfg) => cfg.update_by(d, s, st, acc, steps),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bank::{Load, PICKS, QModel};
    use crate::bank_even::with_traps;
    use crate::bank_g3_pass2b::C_DC_NET;
    use crate::bank_settle::{GUARDED_070, WEIGHTS_070};
    use crate::bank_slow::SLOW;
    use crate::bank_slow_block::BLOCK;

    const LOOP: Slow = Slow {
        m: 32,
        step: 0.05,
        p: 1.5,
        ..SLOW
    };

    const LAW: Law = Law {
        scaled: true,
        ff: None,
        turn: true,
        env: true,
    };

    fn plain_design() -> Design {
        let data = Load {
            c: C_REF,
            tau: 1e-11,
        };
        let none = Load { c: 0.0, tau: 1e-11 };
        Design::new(PICKS[0], (data, none), QModel::Equal)
    }

    fn trapped_design() -> Design {
        with_traps(&plain_design(), 100e-15)
    }

    #[test]
    fn exact_c_dc_includes_all_motional_capacitors() {
        let plain = plain_design();
        let trapped = trapped_design();
        assert!((c_dc_static(&plain) * 1e12 - 40.0).abs() < 1e-9);
        assert!((c_dc(&plain) * 1e12 - 56.363_636_363_6).abs() < 1e-6);
        assert!((c_dc_static(&trapped) * 1e12 - 40.366_666_666_7).abs() < 1e-6);
        assert!((c_dc(&trapped) - C_DC_NET).abs() < 1e-15);
        assert!(c_dc_ratio(&trapped) > 1.41 && c_dc_ratio(&trapped) < 1.42);
        let k0_old = c_dc_static(&trapped) * trapped.pick.f;
        assert!((k0_exact(&trapped) / k0_old - c_dc_ratio(&trapped)).abs() < 1e-12);
    }

    #[test]
    fn resistive_symtree_step_fixes_72x_under_sizing() {
        let d = trapped_design();
        let g_dc = 0.9165e-3;
        let tau_cyc = tau_dc_cycles(&d, g_dc);
        assert!(tau_cyc > 0.60 && tau_cyc < 0.65, "tau_cyc={tau_cyc}");
        assert!((tau_dc_seconds(&d, g_dc) * d.pick.f - tau_cyc).abs() < 1e-12);
        let (d0_old, _) = LAW.steps(&LOOP, &d, 1e-11, &BLOCK);
        assert!((d0_old * 1e9 - 4.857).abs() < 0.01, "d0_old={d0_old:e}");
        let cfg = GdcConfig::new(g_dc);
        assert!(cfg.is_resistive(&d, &LOOP));
        assert_eq!(cfg.p_dc(&d, &LOOP), 0.0);
        let d0_new = cfg.d0(&d, &LOOP);
        let ratio = d0_new / d0_old;
        assert!(ratio > 70.0 && ratio < 76.0, "ratio={ratio}");
        let dv_step = d0_new * h_dc(&d, LOOP.m, g_dc);
        let want_dv = LOOP.step * WAVE_MARGIN * d.pick.vdd;
        assert!((dv_step - want_dv).abs() < 1e-15);
    }

    #[test]
    fn h_dc_smoothly_recovers_capacitive_limit_as_g_dc_vanishes() {
        let d = trapped_design();
        let lim = (LOOP.m as f64 / d.pick.f) / c_dc(&d);
        assert_eq!(h_dc(&d, LOOP.m, 0.0), lim);
        assert_eq!(tau_dc_seconds(&d, 0.0), f64::INFINITY);
        assert_eq!(tau_dc_cycles(&d, 0.0), f64::INFINITY);
        let mut prev_err = f64::INFINITY;
        for exp in [6, 9, 12, 15, 18] {
            let g = 10f64.powi(-exp);
            let h = h_dc(&d, LOOP.m, g);
            assert!(h.is_finite() && h > 0.0 && h <= lim);
            let rel = (lim - h) / lim;
            assert!(rel <= prev_err, "exp={exp}: {rel} > {prev_err}");
            prev_err = rel;
        }
        assert!(prev_err < 1e-12);
        let cap = GdcConfig::capacitive();
        assert!(!cap.is_resistive(&d, &LOOP));
        assert_eq!(cap.p_dc(&d, &LOOP), LOOP.p);
        let want_d0 = LOOP.step * WAVE_MARGIN * d.pick.vdd * k0_exact(&d) / LOOP.m as f64;
        assert!((cap.d0(&d, &LOOP) / want_d0 - 1.0).abs() < 1e-12);
    }

    #[test]
    fn update_by_preserves_harmonics_and_applies_p_dc() {
        let d = trapped_design();
        let start = Drive {
            j: d.bank.harmonics().map(|_| Cx::new(1e-6, -2e-6)).collect(),
            dc: 10e-6,
        };
        let acc = Acc {
            dc: -17,
            k: vec![[5, -3], [-2, 4], [1, 1], [-4, -2], [3, -1]],
        };
        let cfg_res = GdcConfig::new(0.9165e-3);
        let steps = cfg_res.steps(&LOOP, &LAW, &d, 1e-11, &BLOCK);
        let mut st_ref = State::new(&start);
        let mut st_res = State::new(&start);
        let out_ref = LOOP.update_by(&mut st_ref, &acc, &steps);
        let out_res = cfg_res.update_by(&d, &LOOP, &mut st_res, &acc, &steps);
        assert_eq!(st_res, st_ref);
        assert_eq!(out_res.j, out_ref.j);
        assert_eq!(out_res.dc, st_res.i.dc);
        assert!((out_ref.dc - (st_ref.i.dc - LOOP.p * steps.0)).abs() < 1e-24);

        let cfg_cap = GdcConfig::capacitive();
        let mut st_cap = State::new(&start);
        let out_cap = cfg_cap.update_by(&d, &LOOP, &mut st_cap, &acc, &steps);
        assert_eq!(out_cap, out_ref);

        let cfg_mut = GdcConfig::with_p_dc(0.9165e-3, 2.0);
        let mut st_mut = State::new(&start);
        let out_mut = cfg_mut.update_by(&d, &LOOP, &mut st_mut, &acc, &steps);
        assert!((out_mut.dc - (st_mut.i.dc - 2.0 * steps.0)).abs() < 1e-24);
    }

    #[test]
    fn frozen_guarded_070_remains_untouched() {
        assert_eq!(
            (
                GUARDED_070.window,
                GUARDED_070.on,
                GUARDED_070.off,
                GUARDED_070.scale
            ),
            (16, 0.375, 0.625, 0.1875)
        );
        assert_eq!(WEIGHTS_070, [2.0, 0.5, 0.5, 0.625, 0.5]);
    }
}
