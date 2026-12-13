//! App 2 on the engine array (#46, #976): the native zero-heap scalar
//! Q16.16 Kalman filter `spec/lang/examples/scoped/ekf_1d_q16.rc`, one
//! [`STREAM_STEPS`]-step stream per event, for App 4's battery ledger.
//!
//! **The run.** Each `// run:` line of the file is one record: its
//! received cells (`xs[0]`, `ps[0]`, `us`, `zs`) go to
//! `recant_engine::map::map_mem` alone, which takes its first cluster
//! that holds the registers ([`STREAM_PES`] PEs). The mapping runs
//! forward on the array; its sent cells must be the run line's stated end
//! store and `recant_mir::interp`'s, every cell not sent must end at 0,
//! every register must be back at its start with empty latches, and the
//! backward run from the end must give back the start state. [`run`]
//! refuses any other result, and every record must map to the same
//! configuration (only the input streams differ).
//!
//! **Ledger.** One event's energy at one stage-2 point is the envelope of
//! the records' forward [`Ledger::of`] totals; its tank is
//! `recant_engine::apps_tank::profile` of the one configuration. Baseline
//! A is `ekf_q16` scaled from its [`EKF_STEPS`] steps to
//! [`STREAM_STEPS`]: a 4-state range-bearing EKF, another filter [I]. That
//! filter as `std/ekf_q16.rc` does not map onto the array (its store words
//! pass the registers of `map_mem`'s 12 PEs); App 2's tick prices it on
//! Recant-Core ([`crate::apps_auv_ekf`]).

use recant_ast::runs::{Outcome, runs};
use recant_engine::apps_orbital::mid_eta;
use recant_engine::apps_tank::{self, TankProfile};
use recant_engine::baseline::Baseline;
use recant_engine::config::Config;
use recant_engine::counters::Counters;
use recant_engine::ledger::{Ledger, Mode, Shape};
use recant_engine::map::map_mem;
use recant_engine::prices::Prices;
use recant_mir::ir::Dir;
use recant_mir::wf;

use crate::apps_auv::{EKF_STEPS, TICK_HZ};

/// The filter's source, its path in the repo and its text.
pub const STREAM_FILE: &str = "spec/lang/examples/scoped/ekf_1d_q16.rc";
const SOURCE: &str = include_str!("../../../spec/lang/examples/scoped/ekf_1d_q16.rc");

/// The filter steps of one stream: one event [I].
pub const STREAM_STEPS: usize = 12;

/// The PEs the mapping must take (`map_mem`'s first cluster that holds
/// the 31 registers of a site).
pub const STREAM_PES: usize = 4;

/// The interpreter's fuel and iteration budget for the reference runs.
const FUEL: u32 = 64;
const BUDGET: u32 = 1 << 12;

/// One event's checked runs (module docs).
#[derive(Clone, Debug)]
pub struct Stream {
    /// The records (`// run:` lines), every one checked.
    pub records: usize,
    /// The PEs of the mapping (its sites).
    pub pes: usize,
    /// Array cycles of one record.
    pub cycles: u64,
    /// The configuration every record maps to.
    pub config: Config,
    /// Its shape.
    pub shape: Shape,
    /// Each record's forward counters.
    pub forward: Vec<Counters>,
}

/// The data memory: `xs[0..13]`, `ps[0..13]`, `us[0..12]`, `zs[0..12]`.
const MSIZE: usize = 2 * (STREAM_STEPS + 1) + 2 * STREAM_STEPS;

/// The received flat cells of a store of `vars` variables.
fn received(vars: usize) -> Vec<usize> {
    let ps = vars + STREAM_STEPS + 1;
    [vars, ps]
        .into_iter()
        .chain(ps + STREAM_STEPS + 1..vars + MSIZE)
        .collect()
}

fn one(c: &wf::Checked, recv: &[usize], start: &[u32], end: &[u32]) -> Result<Stream, String> {
    let rec: Vec<u32> = recv.iter().map(|&i| start[i]).collect();
    if (0..start.len()).any(|i| !recv.contains(&i) && start[i] != 0) {
        return Err("a run line with a cell not received".into());
    }
    let m = map_mem(c, MSIZE, recv, &[vec![rec]]).map_err(|e| e.to_string())?;
    let mut run = m.plan.execute().map_err(|e| format!("{e:?}"))?;
    let want = recant_mir::interp::run(c, Dir::Forward, FUEL, BUDGET, start)
        .map_err(|s| format!("interp: {s:?}"))?;
    if want != end {
        return Err("the interpreter differs from the run line".into());
    }
    let sent: Vec<u32> = m.sent.iter().map(|&i| end[i]).collect();
    if m.outputs(&run) != [vec![sent]] {
        return Err("the array differs from the run line".into());
    }
    if (0..end.len()).any(|i| !m.sent.contains(&i) && end[i] != 0) {
        return Err("a cell not sent does not end at 0".into());
    }
    let s = run.engine.state();
    if s.regs != run.initial.regs || s.latches.iter().flatten().any(Option::is_some) {
        return Err("registers or latches not clean after the run".into());
    }
    let forward = run.engine.counters().clone();
    let cycles = forward.cycles;
    let back = run.engine.run(cycles, true).map_err(|f| format!("{f:?}"))?;
    if back != cycles || run.engine.state() != &run.initial {
        return Err("the backward run does not give back the start".into());
    }
    Ok(Stream {
        records: 1,
        pes: m.regs.len(),
        cycles,
        shape: Shape::of(&m.plan.config),
        config: m.plan.config,
        forward: vec![forward],
    })
}

/// Every run line of the filter mapped, run and checked (module docs).
pub fn run() -> Result<Stream, String> {
    let at = |e: String| format!("{STREAM_FILE}: {e}");
    let p = recant_syntax::parse_checked(SOURCE).map_err(|d| at(format!("{d:?}")))?;
    let m = recant_mir::lower::lower(&p).map_err(|d| at(format!("{d:?}")))?;
    let c = wf::check(&m).map_err(|d| at(format!("{d:?}")))?;
    let vars = c.module().vars.len();
    let recv = received(vars);
    let mut out: Option<Stream> = None;
    for (i, r) in runs(SOURCE).map_err(at)?.iter().enumerate() {
        let Outcome::Ok(end) = &r.want else {
            return Err(at(format!("run line {i} stops")));
        };
        if r.start.len() != vars + MSIZE {
            return Err(at(format!("run line {i}: another store")));
        }
        let s = one(&c, &recv, &r.start, end).map_err(|e| at(format!("run line {i}: {e}")))?;
        if s.pes != STREAM_PES {
            return Err(at(format!("run line {i}: {} PEs", s.pes)));
        }
        match &mut out {
            None => out = Some(s),
            Some(o) if o.config == s.config => {
                o.records += 1;
                o.forward.extend(s.forward);
            }
            Some(_) => return Err(at(format!("run line {i}: another configuration"))),
        }
    }
    out.ok_or_else(|| at("no run line".into()))
}

impl Stream {
    /// One event's ledger at `p`, `eta` and `mode`: the records' envelope.
    pub fn ledger(&self, p: &Prices, eta: f64, mode: Mode) -> (f64, f64) {
        self.forward.iter().fold((f64::INFINITY, 0.0f64), |a, k| {
            let t = Ledger::of(k, &self.shape, p, eta, mode).total();
            (a.0.min(t.0), a.1.max(t.1))
        })
    }

    /// The event rows `(set, mode, J)`: every pick, mode and η.
    pub fn rows<'a>(&self, prices: &'a [Prices]) -> Vec<(&'a str, Mode, (f64, f64))> {
        let mut out = Vec::new();
        for p in prices {
            for mode in Mode::ALL {
                for &eta in p.etas() {
                    out.push((p.name.as_str(), mode, self.ledger(p, eta, mode)));
                }
            }
        }
        out
    }

    /// The tank of one event: every pick, both modes, at a stream rate of
    /// `TICK_HZ` / [`STREAM_STEPS`] [I].
    pub fn tank(&self, prices: &[Prices]) -> Result<Vec<TankProfile>, String> {
        let hz = TICK_HZ / STREAM_STEPS as f64;
        let mut out = Vec::new();
        for p in prices {
            for mode in Mode::ALL {
                let eta = mid_eta(p);
                let e = self.ledger(p, eta, mode);
                out.push(apps_tank::profile(&[&self.config], p, mode, hz, eta, e)?);
            }
        }
        Ok(out)
    }
}

/// Baseline A's `ekf_q16` row scaled to one [`STREAM_STEPS`]-step stream.
pub fn baseline() -> Result<Baseline, String> {
    let b = Baseline::row(recant_energy::BASELINE_A_TSV, "ekf_q16")?;
    let k = STREAM_STEPS as f64 / EKF_STEPS as f64;
    Ok(Baseline {
        energy: b.energy * k,
        cycles: b.cycles * k,
        ..b
    })
}
