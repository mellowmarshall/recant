//! The prices of the differential η report ([`crate::diff_eta`]): each
//! algorithm's PISA-T counts (the level the core runs, `crate::profile`)
//! priced by `recant_energy::estimate` under the stage-2 sets, with no
//! formula of its own.
//!
//! **No CMOS count is made up.** None of the suites' algorithms is a
//! Baseline A workload (`baseline_a.tsv` measures whole programs, such as
//! a CRC-32 over a buffer, not one byte step), and no RV32IM count of
//! them is measured, so no figure here is a multiplier M or an η* against
//! a CMOS program. What the model does give without one is the energy of
//! a call in units of E_CMOS (the CMOS energy of one RV32 instruction):
//! `estimate` with N_CMOS given as the number of calls gives
//! E_sys/E_CMOS per call. That is **N_CMOS_min**, the CMOS instructions a
//! CMOS program must retire per call for Recant to tie at that η: one
//! that retires more loses to Recant there, one that retires fewer wins.
//!
//! **The η sensitivity.** N_CMOS_min at each η of the set (its own
//! points: CALIBRATED at 10 MHz, UNCALIBRATED at 1 MHz, as each set
//! states) and, with the 10 MHz set's other inputs, at η 0.90, 0.95,
//! 0.977 and 0.99 ([`SWEEP`]). Its two ends are the breakeven regimes of
//! `recant_energy::breakeven`: at η = 1 the **floor** (a CMOS program
//! that retires fewer instructions per call than the floor beats Recant
//! at every η: `Breakeven::Never`), at η = 0 the **ceiling** (one that
//! retires at least the ceiling loses to Recant at every η:
//! `Breakeven::Always`); between them η* is the closed form of
//! `eta_breakeven`. [`price`] checks both ends against `eta_breakeven`
//! itself.
//!
//! **Shares** are each class's part of a call's energy at the set's
//! nominal η (its middle point), the high end; the adiabatic share is
//! the part priced on E_rev (`Base::Rev`), the rest is priced in E_CMOS
//! with nothing recovered.

use crate::diff_eta_run::Measured;
use crate::profile::CLASSES;
use recant_energy::{Base, Breakeven, Params, Range, Reference, estimate, eta_breakeven};

/// The η of the sensitivity sweep, with the 10 MHz set's other inputs.
pub const SWEEP: [f64; 4] = [0.90, 0.95, 0.977, 0.99];

/// The 1 MHz stage-2 set (UNCALIBRATED: its gate is open).
pub const STAGE2_1MHZ: &str = include_str!("../../recant-energy/params/stage2_1mhz.params");

/// One set's figure of one algorithm.
#[derive(Clone, Debug)]
pub struct SetFigure {
    /// The figure's label (`recant_energy::label`).
    pub label: String,
    /// N_CMOS_min at each η point of the set.
    pub at: Vec<(f64, Range)>,
}

/// The prices of one algorithm.
#[derive(Clone, Debug)]
pub struct Priced {
    /// Under each set, in the order given.
    pub sets: Vec<SetFigure>,
    /// N_CMOS_min at each η of [`SWEEP`] (the first set's other inputs).
    pub sweep: Vec<(f64, Range)>,
    /// N_CMOS_min at η = 1.
    pub floor: Range,
    /// N_CMOS_min at η = 0.
    pub ceiling: Range,
    /// Each class's share of a call's energy, first set, nominal η, high
    /// end, in the order of `crate::profile::CLASSES`.
    pub shares: Vec<f64>,
    /// The share priced on E_rev, likewise.
    pub adiabatic: f64,
}

/// The default (10 MHz) and 1 MHz stage-2 sets.
pub fn stage2_sets() -> [Params; 2] {
    let one = recant_energy::parse(STAGE2_1MHZ)
        .unwrap_or_else(|e| panic!("crates/recant-energy/params/stage2_1mhz.params: {e}"));
    [recant_energy::default_set(), one]
}

/// The set's nominal η: its middle point.
pub fn nominal(p: &Params) -> f64 {
    p.eta.0[p.eta.0.len() / 2]
}

/// `p` with η points `etas`.
fn at_etas(p: &Params, etas: &[f64]) -> Params {
    let mut q = p.clone();
    q.eta.0 = etas.to_vec();
    q
}

/// The PISA-T counts of `m`, by class name.
fn counts(m: &Measured) -> Vec<(&'static str, u64)> {
    CLASSES.iter().map(|(c, n)| (*n, m.pisa.get(*c))).collect()
}

/// N_CMOS_min at each η of `p`, and the label of the figure.
fn per_call(p: &Params, m: &Measured) -> Result<(Vec<(f64, Range)>, String), String> {
    let given = Some((m.calls() as u64, Reference::Given));
    let e = estimate(p, &counts(m), "forward", given)?;
    let at = e.at.iter().map(|a| (a.eta, a.ratio)).collect();
    Ok((at, recant_energy::label(p, &e)))
}

/// The breakeven regime of `p` for `m` at `n` CMOS instructions per call,
/// at the low and high ends.
fn regime(p: &Params, m: &Measured, n: f64) -> Result<(Breakeven, Breakeven), String> {
    let total = (n * m.calls() as f64) as u64;
    let b = eta_breakeven(p, &counts(m), "forward", Some((total, Reference::Given)))?;
    Ok((b.lo, b.hi))
}

/// The prices of `m` under `sets` (the first prices the sweep, the ends
/// and the shares). Refused: what `estimate` refuses, a figure that is
/// not finite and positive, a sweep that rises with η, and ends that
/// `eta_breakeven` does not read as `Never` below the floor and `Always`
/// above the ceiling.
pub fn price(sets: &[Params], m: &Measured) -> Result<Priced, String> {
    let first = sets.first().ok_or("no parameter set")?;
    let mut figures = Vec::new();
    for p in sets {
        let (at, label) = per_call(p, m)?;
        figures.push(SetFigure { label, at });
    }
    let (sweep, _) = per_call(&at_etas(first, &SWEEP), m)?;
    let (ends, _) = per_call(&at_etas(first, &[1.0, 0.0]), m)?;
    let (floor, ceiling) = (ends[0].1, ends[1].1);
    let all = figures
        .iter()
        .flat_map(|f| &f.at)
        .chain(&sweep)
        .chain(&ends);
    if let Some((eta, r)) = all.clone().find(|(_, r)| !(r.lo > 0.0 && r.hi.is_finite())) {
        return Err(format!("N_CMOS_min at eta {eta} is {r:?}"));
    }
    if all.clone().any(|(_, r)| r.lo > r.hi) {
        return Err("a figure's low end above its high end".into());
    }
    let chain: Vec<Range> = [ceiling]
        .into_iter()
        .chain(sweep.iter().map(|(_, r)| *r))
        .chain([floor])
        .collect();
    if chain
        .windows(2)
        .any(|w| w[1].lo > w[0].lo || w[1].hi > w[0].hi)
    {
        return Err(format!("N_CMOS_min rises with eta: {chain:?}"));
    }
    let above = regime(first, m, ceiling.hi * (1.0 + 1e-9) + 1.0)?;
    if above != (Breakeven::Always, Breakeven::Always) {
        return Err(format!("above the ceiling eta_breakeven gives {above:?}"));
    }
    let below = floor.lo * (1.0 - 1e-9) - 1.0 / m.calls() as f64;
    if below * m.calls() as f64 >= 1.0 {
        let b = regime(first, m, below)?;
        if b != (Breakeven::Never, Breakeven::Never) {
            return Err(format!("below the floor eta_breakeven gives {b:?}"));
        }
    }
    let (shares, adiabatic) = shares(first, m)?;
    Ok(Priced {
        sets: figures,
        sweep,
        floor,
        ceiling,
        shares,
        adiabatic,
    })
}

/// Each class's share of a call's energy under `p` at its nominal η, the
/// high end, and the share priced on E_rev.
fn shares(p: &Params, m: &Measured) -> Result<(Vec<f64>, f64), String> {
    let q = at_etas(p, &[nominal(p)]);
    let given = Some((m.calls() as u64, Reference::Given));
    let e = estimate(&q, &counts(m), "forward", given)?;
    let a = &e.at[0];
    let names: Vec<&str> = CLASSES.iter().map(|(_, n)| *n).collect();
    let costs = recant_energy::priced(&q, &names)?;
    let shares: Vec<f64> = a.by_class.iter().map(|r| r.hi / a.ratio.hi).collect();
    let rev = costs
        .iter()
        .zip(&shares)
        .filter(|(c, _)| c.base == Base::Rev)
        .map(|(_, s)| s)
        .sum();
    Ok((shares, rev))
}

/// The low, median and high of `xs` (none when empty).
pub fn spread(xs: &[f64]) -> Option<(f64, f64, f64)> {
    let mut v: Vec<f64> = xs.iter().copied().filter(|x| x.is_finite()).collect();
    v.sort_by(f64::total_cmp);
    let n = v.len();
    let mid = match n {
        0 => return None,
        _ if n % 2 == 1 => v[n / 2],
        _ => (v[n / 2 - 1] + v[n / 2]) / 2.0,
    };
    Some((v[0], mid, v[n - 1]))
}
