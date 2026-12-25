//! The kernels' netlists in ngspice (issue #37): the runs at the 1 MHz
//! pick of #290 (SRAM 0.60 V, [`recant_spice::lal2_prefix::PICKS`]) with
//! the median #17 wire, through the chain deck's cache, and their report.
//!
//! **Runs.** Each kernel's vectors go in chunks ([`Kernel::deck`]), one
//! deck per chunk, each followed by trailing waves (the next vectors) so
//! its last vector's deepest pulse ends inside the run, at the kernel's
//! conditions ([`Kernel::conds`]: TT 25 °C, and for the adder also
//! SS −40 °C, the worst corner of #20's slice).
//!
//! **Energy per operation** is the netlist's own energy (its stages' rail
//! taps with their rail wires, and the supply) per measured cycle (one
//! wave each, every level busy from cycle 1). It leaves out the ideal
//! drivers (inputs and end copies) and the stage loads (loads/op), as
//! #20's slice does.

use std::path::Path;

use recant_spice::clocks::Timing;
use recant_spice::lal2_chain::{Chain, Kind};
use recant_spice::lal2_chain_jobs::{self as cj, Job};
use recant_spice::lal2_chain_run::Outcome;
use recant_spice::lal2_prefix::{PICKS, Pick};
use recant_spice::lal2_wire::Quantile;
use recant_spice::s2lal_cache::Cache;
use recant_spice::vdd_flavor::Cond;
use recant_spice::vdd_flavor_runs::Log;

use crate::gates::Half;
use crate::kernels::{KERNELS, Kernel};
use crate::netlist::{Netlist, of_kernel};
use crate::schedule::{MAX_DEPTH, Schedule, chain, halves, output_names, schedule};

/// The wire.
pub const WIRE: Quantile = Quantile::Median;

/// The pick: 1 MHz, SRAM 0.60 V.
pub fn pick() -> Pick {
    PICKS[1]
}

/// A kernel's scheduled netlist and its chunk decks.
pub struct Plan {
    /// The kernel.
    pub kernel: Kernel,
    /// The netlist.
    pub net: Netlist,
    /// Its schedule.
    pub sched: Schedule,
    /// One chain per chunk, with its count of vectors.
    pub chains: Vec<(Chain, usize)>,
}

/// The waves of a deck: the vector before `from` (wave −1), the `n`
/// vectors from `from`, then the next ones until the last of the `n` has
/// left the deepest level.
pub fn waves(vectors: &[Vec<u32>], from: usize, n: usize, s: &Schedule) -> Vec<Vec<u32>> {
    let len = vectors.len();
    if len == 0 {
        return Vec::new();
    }
    let trail = (s.depth().max(0) as usize).div_ceil(8) + 1;
    let start = from % len;
    (0..1 + n + trail)
        .map(|off| vectors[(start + len - 1 + off) % len].clone())
        .collect()
}

/// The plan of kernel `k`: its netlist checked against the interpreter on
/// every vector, each chunk's chain checked (timing rule and values).
pub fn plan(k: &Kernel) -> Result<Plan, String> {
    let (m, net) = of_kernel(k)?;
    let vectors = (k.vectors)();
    net.verify(&m, &vectors)?;
    let sched = schedule(&net);
    if sched.depth() > MAX_DEPTH {
        return Err(format!(
            "{}: {} levels, over {MAX_DEPTH}",
            k.name,
            sched.depth()
        ));
    }
    let mut chains = Vec::new();
    let n = k.deck;
    for (i, c) in vectors.chunks(n).enumerate() {
        let ch = chain(&net, &sched, &waves(&vectors, i * n, c.len(), &sched));
        ch.check()
            .map_err(|e| format!("{} chunk {i}: {e}", k.name))?;
        chains.push((ch, c.len()));
    }
    Ok(Plan {
        kernel: *k,
        net,
        sched,
        chains,
    })
}

/// One finished chunk run.
#[derive(Debug, Clone)]
pub struct Run {
    /// The kernel's name.
    pub kernel: &'static str,
    /// The condition.
    pub cond: Cond,
    /// The chunk.
    pub chunk: usize,
    /// The vectors in it.
    pub vectors: usize,
    /// The deepest level.
    pub depth: isize,
    /// Each stage's half.
    pub halves: Vec<(String, Half)>,
    /// Each stage's level.
    pub levels: Vec<(String, isize)>,
    /// The ideal drivers (inputs and end copies) and the stage loads.
    pub sources: [usize; 2],
    /// The forward and reverse halves' output signals.
    pub outs: [Vec<String>; 2],
    /// The outcome.
    pub o: Outcome,
}

impl Run {
    /// Energy per wave of the units of `half` (`None`: every unit and the
    /// supply), joules.
    pub fn per_op(&self, half: Option<Half>) -> f64 {
        let e: f64 = match half {
            None => self.o.own(),
            Some(h) => (self.o.units.iter())
                .filter(|u| self.halves.iter().any(|x| x.0 == u.0 && x.1 == h))
                .map(|u| u.1.energy)
                .sum(),
        };
        e / self.o.cycles as f64
    }

    /// Stage-load energy per wave, joules.
    pub fn loads(&self) -> f64 {
        self.o.loads / self.o.cycles as f64
    }

    /// The worst use of the tolerances among `names` (empty: every unit),
    /// and the unit.
    pub fn worst(&self, names: &[String]) -> (String, f64) {
        let u = self
            .o
            .units
            .iter()
            .filter(|u| names.is_empty() || names.contains(&u.0));
        u.map(|u| (u.0.clone(), u.1.used()))
            .fold((String::new(), 0.0), |a, b| if b.1 > a.1 { b } else { a })
    }
}

/// The cache key of a chunk run.
pub fn key(k: &Kernel, c: Cond, chunk: usize) -> String {
    let p = pick();
    format!(
        "rmir {} {} {} {} {:e} {} chunk {chunk}",
        k.name,
        c.corner,
        c.temp,
        p.vdd,
        p.ramp,
        WIRE.name()
    )
}

/// A selection of the runs: `KERNEL[:CORNER[:FIRST-LAST]]`, a kernel's
/// runs, at one corner, of the chunks `FIRST ..= LAST`, so that runs can
/// be split across processes and calls.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Sel {
    /// The kernel's name.
    pub kernel: Option<String>,
    /// The corner.
    pub corner: Option<String>,
    /// The chunks.
    pub chunks: Option<(usize, usize)>,
}

impl Sel {
    /// Read a selection.
    pub fn parse(s: &str) -> Result<Sel, String> {
        let mut it = s.split(':');
        let kernel = it.next().map(str::to_string);
        if !KERNELS.iter().any(|k| Some(k.name) == kernel.as_deref()) {
            return Err(format!("unknown kernel in {s}"));
        }
        let corner = it.next().map(str::to_string);
        let chunks = match it.next() {
            Some(r) => {
                let (a, b) = r.split_once('-').ok_or(format!("chunks {r}: FIRST-LAST"))?;
                let n = |x: &str| x.parse::<usize>().map_err(|e| format!("{x}: {e}"));
                Some((n(a)?, n(b)?))
            }
            None => None,
        };
        Ok(Sel {
            kernel,
            corner,
            chunks,
        })
    }

    fn takes(&self, k: &Kernel, c: Cond, chunk: usize) -> bool {
        self.kernel.as_deref().is_none_or(|x| x == k.name)
            && self.corner.as_deref().is_none_or(|x| x == c.corner)
            && self.chunks.is_none_or(|(a, b)| (a..=b).contains(&chunk))
    }
}

/// The chunk runs that `sel` takes, and how many it plans.
pub fn run_all(
    tools: &Path,
    cache: &mut Cache,
    sel: &Sel,
    log: Log,
) -> Result<(Vec<Run>, usize), String> {
    let plans: Vec<Plan> = KERNELS
        .iter()
        .filter(|k| sel.kernel.as_deref().is_none_or(|x| x == k.name))
        .map(plan)
        .collect::<Result<_, _>>()?;
    let p = pick();
    let mut jobs = Vec::new();
    let mut what = Vec::new();
    for pl in &plans {
        for (i, (ch, n)) in pl.chains.iter().enumerate() {
            for &cond in pl.kernel.conds {
                if !sel.takes(&pl.kernel, cond, i) {
                    continue;
                }
                jobs.push(Job {
                    key: key(&pl.kernel, cond, i),
                    chain: ch,
                    cond,
                    t: Timing::new(p.vdd, p.ramp),
                    wiring: Some(cj::wiring(WIRE)?),
                });
                what.push((pl, cond, i, *n));
            }
        }
    }
    let mut out = Vec::new();
    let planned = jobs.len();
    for (j, o) in cj::run_jobs(tools, cache, p.flavor, &jobs, log)? {
        let (pl, cond, chunk, vectors) = what[j];
        let ch = &pl.chains[chunk].0;
        let stages = ch.signals.iter().filter(|x| x.kind != Kind::Driven);
        let driven = ch.signals.len() - stages.clone().count();
        let names = |h: usize| {
            let w = if h == 0 { &pl.net.mid } else { &pl.net.end };
            let bits: Vec<_> = w.iter().flatten().copied().collect();
            output_names(&pl.net, &pl.sched, &bits)
        };
        out.push(Run {
            kernel: pl.kernel.name,
            cond,
            chunk,
            vectors,
            depth: pl.sched.depth(),
            halves: halves(&pl.net, &pl.sched),
            levels: stages.map(|x| (x.name.clone(), x.level)).collect(),
            sources: [driven, ch.loads.len()],
            outs: [names(0), names(1)],
            o,
        });
    }
    Ok((out, planned))
}

/// The runs that are not functional.
pub fn failures(runs: &[Run]) -> usize {
    runs.iter().filter(|r| !r.o.functional()).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waves_handles_empty_and_wraps_non_empty_vectors() {
        let empty = Schedule {
            live: Vec::new(),
            level: Vec::new(),
            last: Vec::new(),
        };
        assert!(waves(&[], 0, 1, &empty).is_empty());
        assert!(waves(&[], 3, 0, &empty).is_empty());

        let sched = Schedule {
            live: vec![true],
            level: vec![7],
            last: vec![None],
        };
        let vecs = vec![vec![10], vec![20], vec![30]];
        assert_eq!(
            waves(&vecs, 0, 2, &sched),
            vec![vec![30], vec![10], vec![20], vec![30], vec![10]]
        );
        assert_eq!(
            waves(&vecs, 1, 1, &sched),
            vec![vec![10], vec![20], vec![30], vec![10]]
        );

        let neg = Schedule {
            live: vec![true],
            level: vec![-1],
            last: vec![None],
        };
        assert_eq!(
            waves(&vecs, 0, 2, &neg),
            vec![vec![30], vec![10], vec![20], vec![30]]
        );
        assert_eq!(
            waves(&vecs, usize::MAX, 2, &sched),
            vec![vec![30], vec![10], vec![20], vec![30], vec![10]]
        );
    }
}
