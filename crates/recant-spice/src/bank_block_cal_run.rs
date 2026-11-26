//! Gate 3's two-pass block calibration (issue #774; the deck:
//! [`crate::bank_block_cal`]): the 4-way rotated block on ideal `SIN`
//! rails at `T/8192`, [`CYCLES`] cycles, the cycles `1 ..= MEASURED` read.
//!
//! - **Pass 1** (no even harmonics on the rails): each rail's equivalent
//!   capacitance `c_block[p]` and net energy. The block copies are sized
//!   from the busiest rail, `R_quads = round(C_REF / 2 / max_p c_block)`
//!   (`4 R_quads` slices). [`freeze`] checks the odd rails within 2 % of
//!   each other, the odd rails above the even ones and every rest above
//!   the ballast's take, and freezes `R_quads` and each rail's
//!   pre-ballast even start.
//! - **Pass 2**: the rails carry the coupled even harmonics, the frozen
//!   start moved by the calibrated ballast
//!   ([`crate::bank_ballast::FinBallast::rails`], [`coupled_evens`]). Its
//!   mean draw gives each rail's split and settled drive
//!   ([`plant_rails`]); `R_quads` and the even start stay frozen.
//!
//! Each pass is a store run ([`crate::bank_cosim_sched`]) under the
//! writable store `dir`, keyed by its deck (with the tag
//! [`crate::bank_block_cal::VERSION`] and its pass), admitted by
//! [`rot_block_bytes`] and recorded on the caller's ledger.
//!
//! **What a pass keeps** ([`cols`]): ngspice keeps and writes only the
//! supply node, each rail's node and draw (the rails' check and the
//! reading) and both wires of every stage signal of the four slices (the
//! logic). The block's logic is
//! [`crate::lal2_chain_logic::check_logic`] over cycles `1 .. CYCLES` on
//! the `SIN` rails, as each slow-loop segment checks it. No tap currents
//! are kept, so a pass's [`Outcome`] ([`outcome`]) carries the logic and
//! the rails' account only: its units' energies are `0`. A pass read from
//! the store keeps its units, so [`Pass::logic`] ([`pass_logic`]) holds
//! on a stored pass as on a fresh one.

use crate::bank::{C_REF, Cx, Design};
use crate::bank_ballast::FinBallast;
use crate::bank_block_cal::{
    CYCLES, Clocks, MEASURED, SLICES, STEPS_PER_RAMP, VERSION, cal_tmax, rail_timing,
    rot_block_bytes, sin_deck,
};
use crate::bank_cosim::{self as bc, Pattern};
use crate::bank_cosim_coupled::Banked;
use crate::bank_cosim_jobs::{Block, Ctx, Job, cond_deck, through_with};
use crate::bank_cosim_rot::{LABEL, block_chain};
use crate::bank_cosim_wire as wire;
use crate::bank_even as be;
use crate::bank_slow_block_logic as sbl;
use crate::clocks::{TICKS, Timing};
use crate::energy::Table;
use crate::harmonic::Even;
use crate::lal2_chain::Chain;
use crate::lal2_chain_logic::{Logic, check_logic};
use crate::lal2_chain_run::{self as cr, Outcome, Unit};
use crate::s2lal_checks;
use crate::s2lal_tran::{Run, source_flow, steered_threads};
use std::path::Path;

/// The block-cal's clock rails: `φ_p` is the node `ph<p>`.
pub const CAL_RAILS: [&str; TICKS] = ["ph0", "ph1", "ph2", "ph3", "ph4", "ph5", "ph6", "ph7"];

/// The vectors a pass keeps and writes (module notes): `v(vdd)`, each
/// rail's `v(ph<p>)` and `i(vph<p>)`, then [`sbl::logic_cols`].
pub fn cols(chain: &Chain) -> Vec<String> {
    let mut v = vec!["v(vdd)".to_string()];
    v.extend((0..TICKS).flat_map(|p| [format!("v(ph{p})"), format!("i(vph{p})")]));
    v.extend(sbl::logic_cols(chain));
    v
}

/// A pass's outcome from its `logic` (module notes): the units' checks,
/// the rails' flows over cycles `1 .. CYCLES`, no tap energies. The
/// per-cycle energies (each unit's and the run's) are `0`, one entry per
/// cycle, so the store reads the outcome back
/// ([`crate::lal2_chain_jobs::from_numbers`] wants `cycles` of them).
pub fn outcome(tab: &Table, t: &Timing, logic: &Logic) -> Result<Outcome, String> {
    let (a, b) = (t.cycle(), CYCLES as f64 * t.cycle());
    let cycles = CYCLES - 1;
    let mut o = Outcome {
        cycles,
        clocks: Default::default(),
        clamps: Default::default(),
        supply: Default::default(),
        gated: Default::default(),
        extra: Default::default(),
        loads: 0.0,
        start: logic.units.iter().map(|u| u.start).fold(0.0, f64::max),
        points: tab.get("time").map_or(0, Vec::len),
        units: Vec::new(),
        by_cycle: vec![cr::CycleEnergy::default(); cycles],
    };
    for p in 0..TICKS {
        o.clocks = o.clocks + source_flow(tab, &format!("vph{p}"), &format!("ph{p}"), a, b)?;
    }
    o.units = logic
        .units
        .iter()
        .map(|u| {
            let x = Unit {
                track: u.track,
                swing: u.swing,
                rule: u.rule,
                by_cycle: vec![[0.0; 2]; cycles],
                ..Unit::default()
            };
            (u.name.clone(), x)
        })
        .collect();
    Ok(o)
}

/// No even harmonics on any rail (Pass 1).
pub const NO_EVENS: [Even; TICKS] = [Even {
    amp: [0.0; 3],
    phase: [0.0; 3],
}; TICKS];

/// One pass's block and its per-rail reading.
#[derive(Debug, Clone)]
pub struct Pass {
    /// The block (stored under [`LABEL`]).
    pub block: Block,
    /// Per rail, the equivalent capacitance at the fundamental, F.
    pub c_block: [f64; TICKS],
    /// Per rail, the net energy per cycle, J.
    pub blk_net: [f64; TICKS],
    /// Per rail, the mean draw `0 ..= ORDER`, A.
    pub mean: Vec<Vec<Cx>>,
    /// The run's estimate, bytes.
    pub bytes: u64,
    /// The block's logic functional ([`check_logic`] over the run, every
    /// unit within the tolerances) on all four rotated slices
    /// ([`pass_logic`]).
    pub logic: bool,
}

/// Whether a pass's `o` is functional and its units are `chain`'s on
/// the four rotated slices ([`crate::bank_cosim_rot::covers_slices`]).
pub fn pass_logic(chain: &Chain, o: &Outcome) -> bool {
    let names: Vec<String> = o.units.iter().map(|u| u.0.clone()).collect();
    o.functional() && crate::bank_cosim_rot::covers_slices(chain, &names)
}

/// The block-cal deck at `cx`'s pick with the rails' `evens`, tagged
/// with `pass`.
pub fn deck(cx: &Ctx, evens: &[Even; TICKS], pass: usize) -> Result<String, String> {
    let mut chain = block_chain(CYCLES)?;
    cx.apply_cells(&mut chain);
    let t = &cx.timing;
    let body = cr::deck(&chain, &cx.bench.setup.pair, t, Some(&cx.wiring));
    let mut s = sin_deck(&body, t, evens)?;
    s += &format!("* step ramp/{STEPS_PER_RAMP}\n* {VERSION} pass {pass}\n");
    Ok(s)
}

/// A pass's estimate at `cx`'s pick, bytes ([`rot_block_bytes`] of the
/// pass's kept vectors, [`cols`], on its `SIN` clocks).
pub fn pass_bytes(cx: &Ctx) -> Result<u64, String> {
    let mut chain = block_chain(CYCLES)?;
    cx.apply_cells(&mut chain);
    let n = cols(&chain).len();
    let shape = &cx.timing.shape;
    Ok(rot_block_bytes(
        (CYCLES, Clocks::Sin),
        shape,
        Some(STEPS_PER_RAMP),
        n,
        SLICES,
    ))
}

fn job<'a>(cx: &'a Ctx, evens: &[Even; TICKS], pass: usize) -> Result<Job<'a>, String> {
    let mut chain = block_chain(CYCLES)?;
    cx.apply_cells(&mut chain);
    let (b, t) = (&cx.bench, &cx.timing);
    let rail_t = rail_timing(t, evens)?;
    let body = deck(cx, evens, pass)?;
    let key_deck = cond_deck(b.tools(), cx.cond, &body)?;
    let v = cols(&chain);
    let threads = cx.threads.max(1);
    Ok(Job {
        key: wire::key("block", &format!("rot4 pass{pass}"), &key_deck),
        names: cr::unit_names(&chain),
        bytes: pass_bytes(cx)?,
        threads,
        cols: std::iter::once("time".to_string())
            .chain((0..TICKS).flat_map(|p| [format!("v(ph{p})"), format!("i(vph{p})")]))
            .collect(),
        run: Box::new(move || {
            chain.check()?;
            let r = Run {
                title: &format!("rot4 block-cal pass {pass}"),
                temp: b.setup.temp,
                vdd: t.vdd,
                tstop: CYCLES as f64 * t.cycle(),
                tmax: cal_tmax(t),
                saved: Some(&[]),
            };
            let tab = steered_threads(b.tools(), &r, threads, &body, ("", ""), &v)?.0;
            s2lal_checks::rails(&tab, &rail_t, CYCLES)?;
            let logic = check_logic(&tab, t, t, &chain, &CAL_RAILS, 1..CYCLES)?;
            Ok((outcome(&tab, t, &logic)?, tab))
        }),
    })
}

/// The equivalent capacitance of a draw `i1` at the fundamental, F.
pub fn c_of(d: &Design, i1: Cx) -> f64 {
    (i1 / d.target(1)).im / d.w(1)
}

/// Run (or read) pass `pass` with the rails' `evens` through the store
/// `dir`.
pub fn run_pass(cx: &Ctx, dir: &Path, evens: &[Even; TICKS], pass: usize) -> Result<Pass, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let j = job(cx, evens, pass)?;
    let bytes = j.bytes;
    let (outcome, tab) = through_with(dir, None, vec![j])?.remove(0);
    let mut chain = block_chain(CYCLES)?;
    cx.apply_cells(&mut chain);
    let logic = pass_logic(&chain, &outcome);
    let rails = (0..TICKS)
        .map(|ph| bc::block_cycles(&tab, &cx.timing, ph, MEASURED + 1))
        .collect::<Result<Vec<_>, _>>()?;
    let mean: Vec<Vec<Cx>> = rails.iter().map(|r| bc::mean_current(r)).collect();
    let d = &cx.design;
    let c_block = std::array::from_fn(|p| c_of(d, mean[p][1]));
    let blk_net = std::array::from_fn(|p| {
        let r = &rails[p];
        r.iter().map(|y| y.delivered - y.recovered).sum::<f64>() / r.len() as f64
    });
    Ok(Pass {
        block: Block {
            pattern: LABEL,
            outcome,
            cycles: rails[bc::PHASE].clone(),
            rails,
        },
        c_block,
        blk_net,
        mean,
        bytes,
        logic,
    })
}

/// What Pass 1 freezes: the rotated blocks per rail and each rail's
/// pre-ballast start (its even start among it).
#[derive(Debug, Clone)]
pub struct Frozen {
    /// Rotated blocks on every rail (`4 R_quads` slices).
    pub r_quads: usize,
    /// The rails at Pass 1 (pre-ballast).
    pub rails: Vec<Banked>,
    /// `(max_odd − min_odd) / max_odd` of `c_block`.
    pub odd_spread: f64,
    /// The largest odd and even `c_block`, F.
    pub max_odd_even: (f64, f64),
}

/// `R_quads` for the rails' capacitances `c` (module notes).
pub fn r_quads(c: &[f64; TICKS]) -> usize {
    let max = c.iter().copied().fold(0.0, f64::max);
    (0.5 * C_REF / max).round().max(1.0) as usize
}

/// The odd rails' spread and the largest odd and even capacitance.
pub fn symmetry(c: &[f64; TICKS]) -> (f64, f64, f64) {
    let odd = || c.iter().skip(1).step_by(2).copied();
    let (hi, lo) = (odd().fold(0.0, f64::max), odd().fold(f64::MAX, f64::min));
    let even = c.iter().step_by(2).copied().fold(0.0, f64::max);
    ((hi - lo) / hi, hi, even)
}

/// Pass 1's checks and what it freezes (module notes), with the ballast
/// `fb` (calibrated) on the rails.
pub fn freeze(cx: &Ctx, p1: &Pass, fb: &FinBallast) -> Result<Frozen, String> {
    let (spread, odd, even) = symmetry(&p1.c_block);
    if spread > 0.02 || odd <= even {
        return Err(format!(
            "rotated block not symmetric: odd spread {spread:.4}, max odd {odd:e} F, max even {even:e} F"
        ));
    }
    let r = r_quads(&p1.c_block);
    let d = &cx.design;
    let rails = crate::bank_phases::rails_with(
        d,
        std::slice::from_ref(&p1.block),
        Pattern::Random,
        cx.stage.tau,
        Some(r),
    )?;
    fb.rails(d, &rails)?;
    Ok(Frozen {
        r_quads: r,
        rails,
        odd_spread: spread,
        max_odd_even: (odd, even),
    })
}

/// The coupled even harmonics of each rail: the frozen start moved by the
/// calibrated ballast `fb`, in each rail's own reference.
pub fn coupled_evens(d: &Design, f: &Frozen, fb: &FinBallast) -> Result<[Even; TICKS], String> {
    let r = fb.rails(d, &f.rails)?;
    let mut out = NO_EVENS;
    for (e, x) in out.iter_mut().zip(&r) {
        *e = be::even_of(x.even.unwrap_or_default(), d.pick.vdd);
    }
    Ok(out)
}

/// The coupled plant's rails (pre-ballast) from Pass 2: its split and
/// settled drive per rail at the frozen `R_quads`, the frozen even start.
pub fn plant_rails(cx: &Ctx, f: &Frozen, p2: &Pass) -> Result<Vec<Banked>, String> {
    let mut rails = crate::bank_phases::rails_with(
        &cx.design,
        std::slice::from_ref(&p2.block),
        Pattern::Random,
        cx.stage.tau,
        Some(f.r_quads),
    )?;
    for (r, x) in rails.iter_mut().zip(&f.rails) {
        r.even = x.even;
    }
    Ok(rails)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lal2_chain_logic::UnitLogic;

    /// A pass's outcome survives the store: what `wire::encode` writes,
    /// `wire::decode` reads back whole (a block-cal pass whose outcome
    /// had no per-cycle entries failed its own read-back, #774 Step 1).
    #[test]
    fn a_pass_outcome_round_trips_through_the_store() {
        let t = Timing::new(0.7, 1e-10);
        let end = (CYCLES + 1) as f64 * t.cycle();
        let mut tab = Table::new();
        tab.insert("time".into(), vec![0.0, end]);
        for p in 0..TICKS {
            tab.insert(format!("v(ph{p})"), vec![0.35, 0.35]);
            tab.insert(format!("i(vph{p})"), vec![1e-6, 1e-6]);
        }
        let units = ["a", "b"]
            .map(|n| UnitLogic {
                name: n.into(),
                start: 0.01,
                swing: 0.02,
                track: 0.03,
                rule: 0.04,
            })
            .to_vec();
        let o = outcome(&tab, &t, &Logic { units }).unwrap();
        let names: Vec<String> = o.units.iter().map(|u| u.0.clone()).collect();
        let cols = vec!["time".to_string(), "v(ph0)".to_string()];
        let bytes = wire::encode(&o, &tab, &cols).unwrap();
        let (back, got) = wire::decode(&bytes, &names).expect("read back whole");
        assert_eq!(back, o);
        assert_eq!(got.get("time"), tab.get("time"));
    }
}
