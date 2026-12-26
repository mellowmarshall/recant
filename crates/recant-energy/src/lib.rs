//! The energy cost model (issue #262, part of #24; #142's reference
//! design): a real program's measured step counts, by class, turned into
//! an energy figure against CMOS, every input tagged by its source. A
//! figure is labelled by its parameter set ([`label`]): UNCALIBRATED unless
//! the simulation gate (#23) is closed at the set's pick (#24's rule),
//! whether or not the set's model inputs (E_cell, D, η) come from our
//! simulations; the label says which, and lists the [I] inputs (class
//! costs and composition assumptions) that carry the figure, CALIBRATED
//! or not.
//!
//! This doc is the one statement of the model. The parameter set and its
//! format are in [`params`]; the default set is the generated data file
//! `params/stage2_10mhz.params` ([`DEFAULT`]; [`calibrate`] states how the
//! stage-2 sets are computed from the measured tables, [`measured`]).
//! The counts come from
//! `recant profile` (crates/recant-cli/src/profile.rs defines the
//! classes), which prints the figures (`--energy`).
//!
//! **The model.** All energies are in units of E_CMOS, the CMOS energy of
//! one operation. At a clock efficiency η, one data operation costs
//!
//! ```text
//! E_rev = E_cell/E_CMOS + (1 − η) · D/E_CMOS        (#142, comment 6620056161)
//! ```
//!
//! and one step of class c costs E_c = K_c · E_rev (`rev`) or K_c (`cmos`,
//! nothing recovered). The system figure and the multiplier are
//!
//! ```text
//! E_sys/E_CMOS = Σ_c count_c · E_c / N_CMOS,        M = 1 / (E_sys/E_CMOS)
//! ```
//!
//! over every class the profile counts: the data operations (forward,
//! uncompute, burn) and the steps #142's model left out (park, memory,
//! control; #142 stage 2, finding 4). The **data-only** figure is the same
//! sum over the `data` classes alone: #142's form,
//! E_prog ≈ N·(1 + u)·E_rev + N_burn·E_burn. Each figure is a range: its
//! low end takes every input at its low end, its high end every input at
//! its high end (the sum rises with each input at a fixed η), and the
//! multiplier's ends are the inverses, swapped.
//!
//! **N_CMOS**, the operation count of the CMOS program, is the program's
//! forward data operations at the counted level, unless an explicit
//! reference count is given (`--cmos-ops`) or measured (`--cmos-rv32`). So the CMOS program is assumed
//! to run the same data operations, each once, and nothing else: no
//! uncompute, and no control or memory steps of its own. **Limits:** a
//! lifted program's forward count is not the CMOS program's count (lifted
//! ChaCha has 158 forward PISA-T operations for the round's 12, #142
//! stage 2, finding 1), so a lifted figure needs the explicit count
//! (`recant profile --energy --lift` refuses to run without it); and
//! a real CMOS program has control and memory steps too, so pricing them
//! on the reversible side only makes the figure conservative against
//! Recant.
//!
//! **The tags that carry a figure** are the inputs it depends on: E_cell,
//! D and η when a counted class is priced on E_rev, and the cost of each
//! class with steps. A figure is **[SIM]-only** in an input when that
//! input's only source is our own simulation ([`Tag::Sim`]); the output
//! names each such input.

pub mod adiabatic;
pub mod breakeven;
pub mod calibrate;
mod calibrate_render;
pub mod dvfs;
pub mod exch;
pub mod headline;
pub mod measured;
pub mod params;
pub mod pareto;
pub mod pareto_render;
pub mod scenario;
mod scenario_params;
pub mod scenario_report;
use std::collections::HashMap;

pub use breakeven::{
    Breakeven, EtaBreakeven, eta_breakeven, eta_breakeven_of, eta_breakeven_point,
};
pub use params::{Base, CALIBRATED, Calibration, Cost, Params, Tag, UNCALIBRATED, Value, parse};

/// Width of one architectural machine word, in bits.
pub const WORD_BITS: u64 = 32;

/// The default parameter set: the stage-2 set at the 10 MHz pick (CALIBRATED, gate closed;
/// its [I] inputs stay [I]).
pub const DEFAULT: &str = include_str!("../params/stage2_10mhz.params");

/// Where the default parameter set is, for the outputs.
pub const DEFAULT_PATH: &str = "crates/recant-energy/params/stage2_10mhz.params";

/// The class costs no simulation measures yet (all [I]).
pub const ASSUMED: &str = include_str!("../params/assumed.params");

/// The measured tables ([`measured`]) the stage-2 sets are made of, as
/// committed, for a reader that prices events from the same sources
/// (the Recant-Core model, #36): the #20 datapath runs.
pub const DATAPATH_TSV: &str = include_str!("../data/lal2_datapath.tsv");

/// Baseline A's energy per workload (#22).
pub const BASELINE_A_TSV: &str = include_str!("../data/baseline_a.tsv");

/// Baseline A's table-driven crc32 (#341), in a table of its own: its
/// run's `crc32_table` row and that run's bitwise `crc32` row (a check
/// against [`BASELINE_A_TSV`]'s). The stage-2 sets are not made from it.
pub const BASELINE_A_CRC32_TABLE_TSV: &str = include_str!("../data/baseline_a_crc32_table.tsv");

/// The #301 2LAL domain's stop and restart energies at TT 25 °C (the
/// switches' part [I]).
pub const RESTART_TSV: &str = include_str!("../data/lal2_restart.tsv");

/// The #419 decks of the front end: the register file's ports, thread
/// select and shared bit line, the index decoder and ID's comparators
/// (the row select in the arm a design choice [I]). No stage-2 set reads
/// it yet: wiring it into the core model is a follow-up.
pub const FRONT_TSV: &str = include_str!("../data/lal2_front.tsv");

/// The #740 hierarchical EXCH-RAM bank slices at 10 MHz (PR #745): the
/// `memory` class of a stage-2 set at a pick that has them ([`exch`]).
pub const EXCH_HIER_TSV: &str = include_str!("../data/lal2_exch_hier.tsv");

/// A low–high range.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Range {
    /// The low end.
    pub lo: f64,
    /// The high end.
    pub hi: f64,
}

impl Range {
    /// The inverse range (the multiplier of a figure); `None` when the
    /// figure can be 0.
    pub fn inverse(self) -> Option<Range> {
        (self.lo > 0.0).then(|| Range {
            lo: 1.0 / self.hi,
            hi: 1.0 / self.lo,
        })
    }
}

/// Where N_CMOS comes from (module doc).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reference {
    /// The program's forward data operations.
    Forward,
    /// An explicit reference count (`--cmos-ops`).
    Given,
    /// A count measured on a CMOS core (`--cmos-rv32`,
    /// crates/recant-baseline/src/kernel.rs).
    Measured,
}

/// The figures at one η.
#[derive(Clone, Debug, PartialEq)]
pub struct AtEta {
    /// The η.
    pub eta: f64,
    /// E_sys/E_CMOS over every class.
    pub ratio: Range,
    /// E_sys/E_CMOS over the data classes alone.
    pub data_only: Range,
    /// Each class's part of `ratio`, in the order of the counts.
    pub by_class: Vec<Range>,
}

/// An input that carries a figure, with its tag.
#[derive(Clone, Debug, PartialEq)]
pub struct Carrier {
    /// The input's name (`class NAME` for a class cost).
    pub name: String,
    /// Its tag.
    pub tag: Tag,
}

/// The figures of one run's counts.
#[derive(Clone, Debug, PartialEq)]
pub struct Estimate {
    /// N_CMOS.
    pub n_cmos: u64,
    /// Where it comes from.
    pub reference: Reference,
    /// The counts, by class.
    pub counts: Vec<(String, u64)>,
    /// The figures at each η of the set.
    pub at: Vec<AtEta>,
    /// The inputs that carry the figures.
    pub carried_by: Vec<Carrier>,
    /// Of those, the ones whose only source is our simulation.
    pub sim_only: Vec<String>,
}

const STACK_CLASSES: usize = 8;

pub(crate) enum Priced<'a> {
    Stack([(&'a Cost, u64); STACK_CLASSES], usize),
    Heap(Vec<(&'a Cost, u64)>),
}

impl<'a> Priced<'a> {
    pub(crate) fn as_slice(&self) -> &[(&'a Cost, u64)] {
        match self {
            Self::Stack(buf, len) => &buf[..*len],
            Self::Heap(vec) => vec.as_slice(),
        }
    }
}

fn pair_name<S: AsRef<str>>((n, _): &(S, u64)) -> &str {
    n.as_ref()
}

fn str_name<S: AsRef<str>>(s: &S) -> &str {
    s.as_ref()
}

fn resolve_costs<'a, T>(
    p: &'a Params,
    items: &[T],
    name_of: impl Fn(&T) -> &str,
    mut push: impl FnMut(&'a Cost, &T),
) -> Result<(), String> {
    let mut missing: Option<&str> = None;
    if p.costs.len() <= 64 {
        let all = if p.costs.len() == 64 {
            u64::MAX
        } else {
            (1u64 << p.costs.len()) - 1
        };
        let mut seen = 0u64;
        for item in items {
            let name = name_of(item);
            match p.costs.iter().position(|c| c.class == name) {
                Some(idx) => {
                    seen |= 1u64 << idx;
                    push(&p.costs[idx], item);
                }
                None if missing.is_none() => missing = Some(name),
                None => {}
            }
        }
        if seen != all
            && let Some(c) = p
                .costs
                .iter()
                .find(|c| !items.iter().any(|x| name_of(x) == c.class))
        {
            return Err(format!("class `{}` is priced but not counted", c.class));
        }
    } else {
        let mut map: HashMap<&str, (usize, &'a Cost)> = HashMap::with_capacity(p.costs.len());
        for (idx, c) in p.costs.iter().enumerate() {
            map.entry(c.class.as_str()).or_insert((idx, c));
        }
        let mut seen = vec![false; p.costs.len()];
        for item in items {
            let name = name_of(item);
            match map.get(name) {
                Some(&(idx, c)) => {
                    seen[idx] = true;
                    push(c, item);
                }
                None if missing.is_none() => missing = Some(name),
                None => {}
            }
        }
        for c in &p.costs {
            if !seen[map[c.class.as_str()].0] {
                return Err(format!("class `{}` is priced but not counted", c.class));
            }
        }
    }
    if let Some(name) = missing {
        return Err(format!("class `{name}` has no cost in the parameter set"));
    }
    Ok(())
}

pub(crate) fn priced_pairs<'a, S: AsRef<str>>(
    p: &'a Params,
    counts: &[(S, u64)],
) -> Result<Priced<'a>, String> {
    if !p.costs.is_empty() && counts.len() <= STACK_CLASSES {
        let mut buf = [(&p.costs[0], 0u64); STACK_CLASSES];
        let mut len = 0;
        resolve_costs(p, counts, pair_name, |c, (_, n)| {
            buf[len] = (c, *n);
            len += 1;
        })?;
        return Ok(Priced::Stack(buf, len));
    }
    let mut out = Vec::with_capacity(counts.len());
    resolve_costs(p, counts, pair_name, |c, (_, n)| out.push((c, *n)))?;
    Ok(Priced::Heap(out))
}

/// The cost line of each class in `classes` (every class the profile
/// counts). Refused: a class with no cost, and a cost for a class not in
/// `classes`.
pub fn priced<'a>(p: &'a Params, classes: &[&str]) -> Result<Vec<&'a Cost>, String> {
    let mut out = Vec::with_capacity(classes.len());
    resolve_costs(p, classes, str_name, |c, _| out.push(c))?;
    Ok(out)
}

/// The cost of one step of `c` at η, in E_CMOS, with every input at its
/// low (`hi` false) or high end: the model's E_c (module doc). Pass 2's
/// calibrated price (`recant_opt::pebble::calibrated`) reads it too.
pub fn per_step(p: &Params, c: &Cost, eta: f64, hi: bool) -> f64 {
    let at = |v: &Value| if hi { v.hi } else { v.lo };
    let e_rev = at(&p.e_cell) + (1.0 - eta) * at(&p.d);
    match c.base {
        Base::Rev => at(&c.k) * e_rev,
        Base::Cmos => at(&c.k),
    }
}

/// The figures of `counts` (class name and steps, each class the profile
/// counts) under `p`. N_CMOS is `given` (a reference count and where it
/// comes from), else the count of the class `forward`. Refused: what
/// [`priced`] refuses, and N_CMOS = 0.
pub fn estimate(
    p: &Params,
    counts: &[(&str, u64)],
    forward: &str,
    given: Option<(u64, Reference)>,
) -> Result<Estimate, String> {
    let priced = priced_pairs(p, counts)?;
    let priced = priced.as_slice();
    let fwd = counts.iter().find(|(n, _)| *n == forward).map(|(_, n)| *n);
    let (n_cmos, reference) = match given {
        Some(g) => g,
        None => (fwd.unwrap_or(0), Reference::Forward),
    };
    if n_cmos == 0 {
        return Err("N_CMOS is 0: no forward operation and no reference count".into());
    }
    let denom = n_cmos as f64;
    let at = p
        .eta
        .0
        .iter()
        .map(|&eta| {
            let e_rev_lo = p.e_cell.lo + (1.0 - eta) * p.d.lo;
            let e_rev_hi = p.e_cell.hi + (1.0 - eta) * p.d.hi;
            let mut by_class = Vec::with_capacity(priced.len());
            let (mut ratio_lo, mut ratio_hi) = (0.0, 0.0);
            let (mut data_lo, mut data_hi) = (0.0, 0.0);
            for &(c, n) in priced {
                let nf = n as f64;
                let (step_lo, step_hi) = match c.base {
                    Base::Rev => (c.k.lo * e_rev_lo, c.k.hi * e_rev_hi),
                    Base::Cmos => (c.k.lo, c.k.hi),
                };
                let r = Range {
                    lo: nf * step_lo / denom,
                    hi: nf * step_hi / denom,
                };
                ratio_lo += r.lo;
                ratio_hi += r.hi;
                if c.data {
                    data_lo += r.lo;
                    data_hi += r.hi;
                }
                by_class.push(r);
            }
            AtEta {
                eta,
                ratio: Range {
                    lo: ratio_lo,
                    hi: ratio_hi,
                },
                data_only: Range {
                    lo: data_lo,
                    hi: data_hi,
                },
                by_class,
            }
        })
        .collect();
    let (mut rev, mut composed, mut stepped_count) = (false, false, 0usize);
    for &(c, n) in priced {
        if n == 0 {
            continue;
        }
        stepped_count += 1;
        rev |= c.base == Base::Rev;
        composed |= rev || matches!(c.k.tag, Tag::Sim | Tag::SimOnI);
    }
    let rev_n = if rev { 3 } else { 0 };
    let assume_n = if composed { p.assumptions.len() } else { 0 };
    let mut carried_by = Vec::with_capacity(rev_n + stepped_count + assume_n);
    if rev {
        for (name, v) in [
            (params::E_CELL, &p.e_cell),
            (params::D, &p.d),
            (params::ETA, &p.eta.1),
        ] {
            carried_by.push(Carrier {
                name: name.to_string(),
                tag: v.tag,
            });
        }
    }
    for &(c, n) in priced {
        if n > 0 {
            carried_by.push(Carrier {
                name: format!("class {}", c.class),
                tag: c.k.tag,
            });
        }
    }
    if composed {
        carried_by.extend(p.assumptions.iter().map(|(n, _)| Carrier {
            name: format!("assume {n}"),
            tag: Tag::I,
        }));
    }
    let sim_only = carried_by
        .iter()
        .filter(|c| matches!(c.tag, Tag::Sim | Tag::SimOnI))
        .map(|c| c.name.clone())
        .collect();
    Ok(Estimate {
        n_cmos,
        reference,
        counts: counts.iter().map(|(n, c)| (n.to_string(), *c)).collect(),
        at,
        carried_by,
        sim_only,
    })
}

/// The default parameter set.
pub fn default_set() -> Params {
    parse(DEFAULT).unwrap_or_else(|e| panic!("{DEFAULT_PATH}: {e}"))
}

/// The class costs of `params/assumed.params`.
pub fn assumed() -> Vec<Cost> {
    params::classes(ASSUMED).unwrap_or_else(|e| panic!("params/assumed.params: {e}"))
}

/// The inputs carrying `e` that are [I]: the ones no simulation measures
/// (class costs and the set's `assume` lines).
pub fn assumed_inputs(e: &Estimate) -> Vec<&str> {
    let i = e.carried_by.iter().filter(|c| c.tag == Tag::I);
    i.map(|c| c.name.as_str()).collect()
}

/// Every [I] input of the set `p` with its source, named as [`label`]
/// names them: its model inputs that are [I], its [I] class costs, then
/// its `assume` lines.
pub fn set_assumed(p: &Params) -> Vec<(String, &str)> {
    let model = [
        (params::E_CELL, &p.e_cell),
        (params::D, &p.d),
        (params::ETA, &p.eta.1),
    ];
    let mut v: Vec<(String, &str)> = model
        .iter()
        .filter(|(_, v)| v.tag == Tag::I)
        .map(|(n, v)| (n.to_string(), v.source.as_str()))
        .collect();
    let classes = p.costs.iter().filter(|c| c.k.tag == Tag::I);
    v.extend(classes.map(|c| (format!("class {}", c.class), c.k.source.as_str())));
    let assumes = p.assumptions.iter();
    v.extend(assumes.map(|(n, s)| (format!("assume {n}"), s.as_str())));
    v
}

/// The label of a figure of `e` under `p`, e.g. `CALIBRATED
/// (stage2-10MHz, sim inputs; gate closed); [I]: ...`: the set's word and
/// name, whether its model inputs (E_cell, D, η) all come from our
/// simulation, whether the gate is open, then the [I] inputs that carry
/// the figure.
pub fn label(p: &Params, e: &Estimate) -> String {
    let c = &p.calibration;
    let word = if c.calibrated {
        CALIBRATED
    } else {
        UNCALIBRATED
    };
    let sim = |v: &Value| matches!(v.tag, Tag::Sim | Tag::SimOnI);
    let inputs = match [&p.e_cell, &p.d, &p.eta.1].into_iter().all(sim) {
        true => "sim inputs",
        false => "assumed inputs",
    };
    let gate = if c.gate_closed {
        "gate closed"
    } else {
        "gate open"
    };
    let head = format!("{word} ({}, {inputs}; {gate})", c.name);
    match assumed_inputs(e).as_slice() {
        [] => format!("{head}; no [I] input"),
        xs => format!("{head}; [I]: {}", xs.join(", ")),
    }
}
