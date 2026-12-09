//! Issue #1489 (Refs #586): Real BSIM-CMG switched-`C_L` trap actuators inside
//! the coupled 8-phase corner loop (`CORNER_SAFE_BANK` `Bypass`, `Code(26)`,
//! `Code(0)`, and diagnostic `5× C_base` at `Code(0)`) plus multi-seed
//! (`Seeded(1..=3)`) extreme bounding-corner ideal-trap coupled `η` / `#142 G`.

use std::path::Path;

use crate::bank::{C_REF, Cx, Design};
use crate::bank_cosim::{self as bc, CoCycle, Pattern, Split, theta};
use crate::bank_cosim_coupled::{Banked, cosim_job_with_cap};
use crate::bank_cosim_deck::{self as deck, CapActDeck, GYRATOR, cap_branch_counts};
use crate::bank_cosim_jobs::{Block, Ctx, block_of, through_with};
use crate::bank_even::{self as be, EVENS};
use crate::bank_trap_cap::{
    self as tc, CapAct, CapBank, CapCode, PREBIAS_PPM, SwitchUnit, drifted_plant,
};
use crate::bank_trap_corners::CORNER_SAFE_BANK;
use crate::clocks::{TICKS, Timing};
use crate::energy::{self, Table};
use crate::lal2_chain_run::Outcome;
use crate::s2lal_tran::col;
use crate::vdd_flavor::Cond;

const fn cnd(corner: &'static str, temp: f64) -> Cond {
    Cond { corner, temp }
}

/// The 4 extreme bounding PVT corners (`SS`/`FF` × `{−40, 125 °C}`) for
/// multi-seed (`Seeded(1..=3)`) ideal-trap coupled `η` / `#142 G`.
pub const EXTREME_CORNERS: [Cond; 4] = [
    cnd("SS", -40.0),
    cnd("SS", 125.0),
    cnd("FF", -40.0),
    cnd("FF", 125.0),
];

/// Held-out operand seeds evaluated on [`EXTREME_CORNERS`].
pub const SEEDS: [u64; 3] = [1, 2, 3];

/// Switched-`C_L` actuator operating mode inside the coupled 8-phase loop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CapMode {
    /// `CORNER_SAFE_BANK` bypass closed (`0 ppm` nominal trap).
    Bypass,
    /// `CORNER_SAFE_BANK` `Code(26)` with `PREBIAS_PPM = 500 ppm` (`0 ppm` nominal).
    Code26,
    /// `CORNER_SAFE_BANK` `Code(0)` tuned on-resonance (worst `125 °C` OFF-leakage state).
    Code0,
    /// Diagnostic `5× C_base` (`275 pF`, fixed fins, no redesign) `Code(0)` tuned on-resonance.
    Cbase5xCode0,
}

impl CapMode {
    /// Capacitor and switch bank geometry of this mode.
    pub const fn bank(self) -> CapBank {
        match self {
            CapMode::Cbase5xCode0 => CapBank {
                c_base: 5.0 * CORNER_SAFE_BANK.c_base,
                ..CORNER_SAFE_BANK
            },
            _ => CORNER_SAFE_BANK,
        }
    }

    /// Digital switch code of this mode.
    pub const fn code(self) -> CapCode {
        match self {
            CapMode::Bypass => CapCode::Bypass,
            CapMode::Code26 => CapCode::Code(26),
            CapMode::Code0 | CapMode::Cbase5xCode0 => CapCode::Code(0),
        }
    }

    /// Short store-label and table tag.
    pub const fn tag(self) -> &'static str {
        match self {
            CapMode::Bypass => "bypass",
            CapMode::Code26 => "code26",
            CapMode::Code0 => "code0",
            CapMode::Cbase5xCode0 => "cbase5x-code0",
        }
    }

    /// Even-trap downward pre-bias (`ppm`) placing this mode on `2ω` resonance.
    pub fn prebias_ppm(self, d: &Design, sw: &SwitchUnit) -> f64 {
        match self {
            CapMode::Bypass => 0.0,
            CapMode::Code26 => PREBIAS_PPM,
            CapMode::Code0 | CapMode::Cbase5xCode0 => {
                resonant_prebias_ppm(d, &self.bank(), sw, self.code())
            }
        }
    }
}

/// Solve exact downward even-trap shift (`ppm`) placing `pulled_y(t2, act, 2ω)`
/// at zero reactance (`Im Z_pulled == 0`).
pub fn resonant_prebias_ppm(d: &Design, bank: &CapBank, sw: &SwitchUnit, code: CapCode) -> f64 {
    if code == CapCode::Bypass {
        return 0.0;
    }
    let act = CapAct::new(bank, sw, code);
    let w2 = d.w(2);
    let react = |pre: f64| {
        let pl = drifted_plant(d, 0.0, pre);
        let t2 = pl.res.iter().find(|r| r.k == 2).expect("k=2 trap");
        (Cx::new(1.0, 0.0) / tc::pulled_y(t2, act, w2)).im
    };
    let (mut lo, mut hi) = (0.0f64, 2000.0f64);
    let (flo, fhi) = (react(lo), react(hi));
    if flo * fhi > 0.0 {
        return 0.0;
    }
    for _ in 0..60 {
        let mid = 0.5 * (lo + hi);
        let fm = react(mid);
        if fm.abs() < 1e-12 || (hi - lo) < 1e-9 {
            return mid;
        }
        if flo * fm <= 0.0 {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    0.5 * (lo + hi)
}

/// One real switched-`C_L` coupled 8-phase test case.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RealTrapCase {
    /// Pick index (`0`: `10 MHz SRAM 0.70 V`, `1`: `1 MHz SRAM 0.60 V`).
    pub pick: usize,
    /// Bounding corner index into `bank_corner_g::BOUNDING_CORNERS`.
    pub corner_idx: usize,
    /// Process and temperature corner.
    pub cond: Cond,
    /// Switched-`C_L` actuator operating mode.
    pub mode: CapMode,
}

const fn rtc(
    pick: usize,
    corner_idx: usize,
    corner: &'static str,
    temp: f64,
    mode: CapMode,
) -> RealTrapCase {
    RealTrapCase {
        pick,
        corner_idx,
        cond: cnd(corner, temp),
        mode,
    }
}

/// 18 live `ngspice 45.2` real switched-`C_L` coupled 8-phase cases (`Random`,
/// `ramp/40`, `6` coupled waves) across `TT 25 °C`, `SS −40 °C`, `SS 125 °C`,
/// `FF 125 °C`: `Code(26)` on all 4 corners × 2 picks, `Code(0)` and `Bypass`
/// on key corners, plus diagnostic `5× C_base` at `1 MHz 0.60 V 125 °C`.
pub const REAL_TRAP_CASES: [RealTrapCase; 18] = [
    rtc(0, 0, "TT", 25.0, CapMode::Code26),
    rtc(0, 1, "SS", -40.0, CapMode::Code26),
    rtc(0, 2, "SS", 125.0, CapMode::Code26),
    rtc(0, 4, "FF", 125.0, CapMode::Code26),
    rtc(0, 0, "TT", 25.0, CapMode::Code0),
    rtc(0, 2, "SS", 125.0, CapMode::Code0),
    rtc(0, 4, "FF", 125.0, CapMode::Code0),
    rtc(0, 2, "SS", 125.0, CapMode::Bypass),
    rtc(1, 0, "TT", 25.0, CapMode::Code26),
    rtc(1, 1, "SS", -40.0, CapMode::Code26),
    rtc(1, 2, "SS", 125.0, CapMode::Code26),
    rtc(1, 4, "FF", 125.0, CapMode::Code26),
    rtc(1, 2, "SS", 125.0, CapMode::Code0),
    rtc(1, 4, "FF", 125.0, CapMode::Code0),
    rtc(1, 1, "SS", -40.0, CapMode::Bypass),
    rtc(1, 2, "SS", 125.0, CapMode::Bypass),
    rtc(1, 2, "SS", 125.0, CapMode::Cbase5xCode0),
    rtc(1, 4, "FF", 125.0, CapMode::Cbase5xCode0),
];

/// Build 8-rail [`Banked`] specs for coupled co-simulation with switched-`C_L` `act`.
pub fn cap_rails(
    d: &Design,
    plant: &Design,
    blocks: &[Block],
    p: Pattern,
    tau: f64,
    act: CapAct<'_>,
) -> Result<Vec<Banked>, String> {
    let random = block_of(blocks, Pattern::Random);
    let lead = Split::new(d, bc::mean_current(&random.cycles)[1], tau);
    (0..TICKS)
        .map(|ph| {
            let i1 = bc::mean_current(&random.rails[ph])[1];
            let split = Split::sharing(d, i1, tau, lead.replicas);
            if split.rest.c < 0.0 || split.rest.c > C_REF {
                return Err(format!("phase {ph}: copies do not fit: {split:?}"));
            }
            let mean = bc::mean_current(&block_of(blocks, p).rails[ph]);
            let even = Some(EVENS.map(|k| {
                be::voltage(
                    tc::rail_y_cap(plant, &split, tau, act, k),
                    split.replicas,
                    mean[k],
                )
            }));
            Ok(Banked {
                ph,
                drive: tc::locked_cap(d, plant, &split, act, &mean),
                split,
                control: None,
                even,
            })
        })
        .collect()
}

/// Extracted cycles and actuator diagnostics of one phase with switched-`C_L` traps.
#[derive(Debug, Clone)]
pub struct CapRailCycles {
    /// Per-cycle [`CoCycle`] with `res = motional + switch_dissipation` and exact `stored`.
    pub cycles: Vec<CoCycle>,
    /// Mean per-cycle resonator motional loss on this phase, J.
    pub mot_j: f64,
    /// Mean per-cycle real BSIM-CMG + contact switch dissipation on this phase, J.
    pub sw_j: f64,
    /// Peak `|v(tp)|` across this phase's even traps over measured cycles, V.
    pub max_vtp_v: f64,
    /// Largest absolute cycle energy balance residual `|CoCycle::residual()|`, J.
    pub max_residual_j: f64,
}

fn trap_sum(pts: &[(f64, Vec<f64>)], f: &dyn Fn(f64, &[f64]) -> f64) -> f64 {
    pts.windows(2)
        .map(|w| 0.5 * (w[1].0 - w[0].0) * (f(w[0].0, &w[0].1) + f(w[1].0, &w[1].1)))
        .sum()
}

/// Extract per-cycle energy and actuator dissipation for phase `ph` from a
/// coupled deck with real switched-`C_L` traps (`ca`).
pub fn cosim_cycles_cap(
    tab: &Table,
    t: &Timing,
    d: &Design,
    (ph, s): (usize, &Split),
    ca: CapActDeck<'_>,
    cycles: usize,
) -> Result<CapRailCycles, String> {
    let base_names = deck::vectors(d, ph, s);
    let mut cols: Vec<Vec<f64>> = base_names
        .iter()
        .map(|n| col(tab, n).map(<[f64]>::to_vec))
        .collect::<Result<_, _>>()?;
    let nb = cols.len() - 2;
    cols[nb].iter_mut().for_each(|x| *x = -*x);
    let (c_on, c_off, _) = cap_branch_counts(ca.bank, ca.code);
    let (c_on_f, c_off_f) = (c_on as f64 * ca.bank.c_lsb, c_off as f64 * ca.bank.c_lsb);
    let mut traps = Vec::new();
    for (m, res) in d.res.iter().enumerate() {
        if res.k % 2 == 0 {
            let itb = cols.len();
            cols.push(col(tab, &format!("v(tb{ph}_{m})"))?.to_vec());
            let itp = cols.len();
            cols.push(col(tab, &format!("v(tp{ph}_{m})"))?.to_vec());
            let iitp = cols.len();
            cols.push(col(tab, &format!("i(vtp{ph}_{m})"))?.to_vec());
            let ion = if c_on > 0 {
                let idx = cols.len();
                cols.push(col(tab, &format!("v(on{ph}_{m})"))?.to_vec());
                Some(idx)
            } else {
                None
            };
            let ioff = if c_off > 0 {
                let idx = cols.len();
                cols.push(col(tab, &format!("v(off{ph}_{m})"))?.to_vec());
                Some(idx)
            } else {
                None
            };
            traps.push((m, itb, itp, iitp, ion, ioff));
        }
    }
    let slices: Vec<&[f64]> = cols.iter().map(Vec::as_slice).collect();
    let time = col(tab, "time")?;
    let nr = d.res.len();
    let (rest, r) = (s.rest, s.replicas as f64);
    let (ib, is) = (nb, nb + 1);
    let odd_c0: f64 = d.res.iter().filter(|x| x.k % 2 == 1).map(|x| x.c0).sum();
    let load_i = |y: &[f64]| {
        let ir = if rest.c > 0.0 {
            (y[0] - y[1 + 3 * nr]) / rest.r()
        } else {
            0.0
        };
        r * y[ib] + ir
    };
    let w_act = |y: &[f64]| -> f64 {
        let mut w = 0.0;
        for &(_, _, itp, _, ion, ioff) in &traps {
            let vtp = y[itp];
            w += 0.5 * ca.bank.c_base * vtp * vtp;
            if let Some(i) = ion {
                w += 0.5 * c_on_f * (vtp - y[i]).powi(2);
            }
            if let Some(i) = ioff {
                w += 0.5 * c_off_f * (vtp - y[i]).powi(2);
            }
        }
        w
    };
    let stored = |y: &[f64]| -> f64 {
        let mut w = 0.5 * odd_c0 * y[0] * y[0];
        for (m, res) in d.res.iter().enumerate() {
            let i = GYRATOR * y[3 + 3 * m];
            w += 0.5 * res.lm * i * i;
            if let Some(&(_, itb, _, _, _, _)) = traps.iter().find(|x| x.0 == m) {
                let vtb = y[itb];
                w += 0.5 * res.c0 * (y[0] - vtb).powi(2)
                    + 0.5 * res.cm * (y[2 + 3 * m] - vtb).powi(2);
            } else {
                w += 0.5 * res.cm * y[2 + 3 * m].powi(2);
            }
        }
        // Note: `delivered - recovered` already integrates `v(bk) * i_rest`,
        // which equals `P_RL + Δ(0.5 * rest.c * v(l)^2)`, so `W_rest` is NOT
        // added to `stored` (avoiding single-cycle double-counting).
        w + w_act(y)
    };
    let (mut out, mut mot_sum, mut sw_sum, mut max_vtp, mut max_res) =
        (Vec::new(), 0.0, 0.0, 0.0f64, 0.0f64);
    for c in 1..cycles {
        let (a, b) = (c as f64 * t.cycle(), (c + 1) as f64 * t.cycle());
        let pts = bc::span(time, &slices, a, b);
        let pl = |y: &[f64]| y[0] * load_i(y);
        let pos = trap_sum(&pts, &|_, y| pl(y).max(0.0));
        let neg = trap_sum(&pts, &|_, y| (-pl(y)).max(0.0));
        let pb = |y: &[f64]| y[0] * r * y[ib];
        let block = (
            trap_sum(&pts, &|_, y| pb(y).max(0.0)),
            trap_sum(&pts, &|_, y| (-pb(y)).max(0.0)),
        );
        let mot = trap_sum(&pts, &|_, y| {
            (0..nr)
                .map(|m| (y[0] - y[1 + 3 * m]).powi(2) / d.res[m].rm)
                .sum()
        });
        let (first, last) = (&pts[0].1, &pts[pts.len() - 1].1);
        let sw_in: f64 = traps
            .iter()
            .map(|&(_, _, itp, iitp, _, _)| {
                energy::integrate(time, slices[itp], slices[iitp], 1.0, a, b).net()
            })
            .sum();
        let sw_diss = sw_in - (w_act(last) - w_act(first));
        for (_, y) in &pts {
            for &(_, _, itp, _, _, _) in &traps {
                max_vtp = max_vtp.max(y[itp].abs());
            }
        }
        let sus = trap_sum(&pts, &|_, y| y[0] * y[is]);
        let wave = pts
            .iter()
            .map(|(x, y)| (y[0] - d.target_at(theta(t, ph, *x))).abs())
            .fold(0.0, f64::max);
        let v = bc::harmonics(&pts, t, ph, crate::bank::ORDER);
        let band = pts
            .iter()
            .map(|(x, _)| {
                let th = theta(t, ph, *x);
                let y: f64 = v
                    .iter()
                    .enumerate()
                    .skip(1)
                    .map(|(k, h)| (*h * Cx::polar(1.0, k as f64 * th)).re)
                    .sum();
                (v[0].re + y - d.target_at(th)).abs()
            })
            .fold(0.0, f64::max);
        let cyc = CoCycle {
            v,
            band: band / d.pick.vdd,
            wave: wave / d.pick.vdd,
            res: mot + sw_diss,
            delivered: pos,
            recovered: neg,
            block,
            sustained: sus,
            stored: (stored(first), stored(last)),
        };
        max_res = max_res.max(cyc.residual().abs());
        mot_sum += mot;
        sw_sum += sw_diss;
        out.push(cyc);
    }
    let n = out.len().max(1) as f64;
    Ok(CapRailCycles {
        cycles: out,
        mot_j: mot_sum / n,
        sw_j: sw_sum / n,
        max_vtp_v: max_vtp,
        max_residual_j: max_res,
    })
}

/// Complete 8-phase real switched-`C_L` coupled run result.
#[derive(Debug, Clone)]
pub struct CapEight {
    /// Chain functionality and tolerance outcome.
    pub outcome: Outcome,
    /// Per-phase extracted cycles (`res = motional + switch_dissipation`).
    pub cycles: Vec<Vec<CoCycle>>,
    /// Total 8-rail motional loss per cycle, J.
    pub mot_j: f64,
    /// Total 8-rail real BSIM-CMG + contact switch dissipation per cycle, J.
    pub sw_j: f64,
    /// Peak `|v(tp)|` across all 24 traps over cycles `1..=waves`, V.
    pub max_vtp_v: f64,
    /// Worst per-rail energy conservation residual, J.
    pub max_residual_j: f64,
}

/// Run one 8-phase coupled co-simulation with real BSIM-CMG switched-`C_L`
/// trap actuators (`ca`) through store `dir`.
pub fn measure_cap_coupled(
    cx: &Ctx,
    dir: &Path,
    blocks: &[Block],
    p: Pattern,
    waves: usize,
    ca: CapActDeck<'_>,
    tag: &str,
) -> Result<CapEight, String> {
    let act = CapAct::new(ca.bank, ca.sw, ca.code);
    let rails = cap_rails(&cx.design, &cx.design, blocks, p, cx.stage.tau, act)?;
    let job = cosim_job_with_cap(cx, &rails, (p, waves), tag, Some(ca))?;
    let mut runs = through_with(dir, cx.ro_store.as_deref(), vec![job])?;
    let (outcome, tab) = runs.pop().ok_or("missing cap coupled run")?;
    let (mut cycles, mut mot_j, mut sw_j, mut max_vtp_v, mut max_residual_j) =
        (Vec::with_capacity(TICKS), 0.0, 0.0, 0.0f64, 0.0f64);
    for r in &rails {
        let rc = cosim_cycles_cap(
            &tab,
            &cx.timing,
            &cx.design,
            (r.ph, &r.split),
            ca,
            waves + 1,
        )?;
        mot_j += rc.mot_j;
        sw_j += rc.sw_j;
        max_vtp_v = max_vtp_v.max(rc.max_vtp_v);
        max_residual_j = max_residual_j.max(rc.max_residual_j);
        cycles.push(rc.cycles);
    }
    Ok(CapEight {
        outcome,
        cycles,
        mot_j,
        sw_j,
        max_vtp_v,
        max_residual_j,
    })
}
