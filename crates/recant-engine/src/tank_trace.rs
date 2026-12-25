//! The per-cycle clock load of a configuration, for the #18 clock model
//! (`recant-engine-report --tank-trace KERNEL OUT.tsv`).
//!
//! **Op stages.** Each operation is spread over its levels: SE / levels
//! stages on each of its level ticks, tick k after issue on phase k mod
//! 8 of cycle issue + k div 8 (issue at the cycle's first tick). An
//! operation's levels are its latency ([`crate::timing::latency`]); a
//! move's are its word's levels, SE / [`WORD_BITS`] (2 into a link or across a
//! port, 0 from a link), so no phase of a move carries more than a word.
//! [`Mode::Clocked`] clocks every PE's units every cycle
//! ([`crate::stages::unit_se`], the move unit by the same rule), so its
//! load is flat;
//! [`Mode::Gated`] has the issued operations only, and its trace runs
//! until the last operation's last tick.
//!
//! **Hold stages.** A held bit is one 8-stage ring, one stage per phase:
//! every writable register and link latch bit ([`Mode::Clocked`]), the
//! Live and Peak registers and the link latches ([`Mode::Gated`], NullZero
//! registers stopped: the ledger stops them only past the break-even).
//!
//! **Load.** A phase's load is its whole stages (rounded up) × the
//! carrying stage of the #18 bank model (`Stage::of_data().c`); a cycle's
//! data load is its highest phase. The ballast is
//! `Ballast::plan(Some(BALLAST), …)` (one stage per step, exact) at the
//! 10 MHz pick's swing. `Stage.c` is the bank model's wire-and-gate load;
//! the delivered energy of the #20 decks implies another C_eq, which the
//! report prints beside it, not reconciled.

use std::fmt::Write;

use recant_energy::WORD_BITS;
use recant_spice::bank_lock_ballast::{BALLAST, Ballast};
use recant_spice::bank_trace::Stage;
use recant_spice::tank_schema::{PHASES, tank_trace_header};

use crate::config::Config;
use crate::counters::crossing;
use crate::ledger::{Mode, Shape};
use crate::op::{Class, Op};
use crate::stages::{se, unit_se};
use crate::timing::{TICKS_PER_CYCLE, latency};

/// One cycle of the trace.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// The cycle.
    pub cycle: u64,
    /// Operation stages on each phase.
    pub op_stages: [f64; PHASES],
    /// Held-bit stages on every phase.
    pub hold_stages: u64,
    /// The highest phase's load, F.
    pub data_f: f64,
    /// The ballast, F.
    pub ballast_f: f64,
    /// The ballast's enable energy, J.
    pub enable_j: f64,
}

/// A configuration's trace.
#[derive(Clone, Debug, PartialEq)]
pub struct Trace {
    /// The mode.
    pub mode: Mode,
    /// Its cycles.
    pub rows: Vec<Row>,
    /// The carrying stage.
    pub stage: Stage,
    /// The ballast's binary-weighted groups.
    pub bits: u32,
    /// The swing of the enables, volts.
    pub vdd: f64,
}

impl Trace {
    /// The highest data load, F.
    pub fn peak_f(&self) -> f64 {
        self.rows.iter().map(|r| r.data_f).fold(0.0, f64::max)
    }

    /// The mean data load, F.
    pub fn mean_f(&self) -> f64 {
        if self.rows.is_empty() {
            return 0.0;
        }
        self.rows.iter().map(|r| r.data_f).sum::<f64>() / self.rows.len() as f64
    }

    /// The ballast's enable energy over the run, J.
    pub fn enable_j(&self) -> f64 {
        self.rows.iter().map(|r| r.enable_j).sum()
    }

    /// The trace as TSV: [`tank_trace_header`], then one line per cycle.
    pub fn tsv(&self) -> String {
        let header = tank_trace_header();
        let mut s = String::with_capacity(header.len() + 1 + self.rows.len() * 128);
        s.push_str(&header);
        s.push('\n');
        for r in &self.rows {
            let _ = write!(s, "{}", r.cycle);
            for x in r.op_stages {
                let _ = write!(s, "\t{x}");
            }
            let _ = writeln!(
                s,
                "\t{}\t{:e}\t{:e}\t{:e}",
                r.hold_stages, r.data_f, r.ballast_f, r.enable_j
            );
        }
        s
    }
}

/// The ticks that `n` SE of `class` are spread over (module docs).
pub fn ticks(class: Class, n: u64) -> Result<u64, String> {
    match class {
        Class::Move if n.is_multiple_of(WORD_BITS) => Ok(n / WORD_BITS),
        Class::Move => Err(format!("a move of {n} SE is not whole words")),
        _ => Ok(latency(class)),
    }
}

/// Add `n` SE of latency `lat` issued at tick `t0` to `ops`.
fn spread(ops: &mut Vec<[f64; PHASES]>, t0: u64, n: u64, lat: u64) {
    if lat == 0 {
        return;
    }
    let end = (t0 + lat - 1) as usize / PHASES;
    if ops.len() <= end {
        ops.resize(end + 1, [0.0; PHASES]);
    }
    let per = n as f64 / lat as f64;
    for k in 0..lat {
        let t = (t0 + k) as usize;
        ops[t / PHASES][t % PHASES] += per;
    }
}

/// The trace of `cfg` in `mode` (module docs), assuming `NullZero` registers
/// are stopped in [`Mode::Gated`].
pub fn rows(cfg: &Config, mode: Mode) -> Result<Trace, String> {
    rows_with_null_stopped(cfg, mode, true)
}

/// Like [`rows`], choosing whether [`Mode::Gated`] stops `NullZero` registers
/// (`true`) or keeps them clocked (`false`, matching [`crate::ledger::Ledger`]
/// below its break-even cycle count).
pub fn rows_with_null_stopped(cfg: &Config, mode: Mode, stop_null: bool) -> Result<Trace, String> {
    let stage = Stage::of_data()?;
    let vdd = recant_spice::bank::PICKS[0].vdd;
    let s = Shape::of(cfg);
    let cycles = cfg.cycles() as usize;
    let mut ops = vec![[0.0; PHASES]; cycles];
    let held = match mode {
        Mode::Clocked => {
            let mut one = Vec::new();
            for c in Class::ALL {
                if let Some(n) = unit_se(c) {
                    spread(&mut one, 0, n * s.pes, ticks(c, n)?);
                }
            }
            let per: [f64; PHASES] = std::array::from_fn(|p| one.iter().map(|r| r[p]).sum());
            ops.fill(per);
            s.regs() + s.link_latches
        }
        Mode::Gated => {
            let mut c = 0u64;
            for _ in 0..cfg.repeat {
                for seg in &cfg.segments {
                    for _ in 0..seg.repeat {
                        for slot in &seg.slots {
                            for (pe, &op) in slot.iter().enumerate() {
                                if op == Op::Nop {
                                    continue;
                                }
                                let n = se(op.class(), crossing(&cfg.topo, pe, op));
                                let lat = ticks(op.class(), n)?;
                                spread(&mut ops, c * TICKS_PER_CYCLE, n, lat);
                            }
                            c += 1;
                        }
                    }
                }
            }
            if stop_null {
                s.held_regs + s.link_latches
            } else {
                s.regs() + s.link_latches
            }
        }
    };
    let hold = held * WORD_BITS;
    let whole = |x: f64| (x - 1e-9).ceil().max(0.0);
    let data: Vec<f64> = ops
        .iter()
        .map(|r| {
            r.iter()
                .map(|&x| whole(x + hold as f64))
                .fold(0.0, f64::max)
                * stage.c
        })
        .collect();
    let plan = Ballast::plan(Some(BALLAST), &data, &stage, vdd);
    let rows = ops
        .iter()
        .zip(&plan.loads)
        .zip(&plan.enable)
        .enumerate()
        .map(|(i, ((op, l), e))| Row {
            cycle: i as u64,
            op_stages: *op,
            hold_stages: hold,
            data_f: l.0,
            ballast_f: l.1,
            enable_j: *e,
        })
        .collect();
    Ok(Trace {
        mode,
        rows,
        stage,
        bits: plan.bits,
        vdd,
    })
}
