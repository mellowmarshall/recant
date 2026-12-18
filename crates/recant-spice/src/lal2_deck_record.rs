//! The deck record of the measured ngspice tables (issue #438):
//! `lal2_front.tsv`, `lal2_datapath.tsv` and `lal2_restart.tsv` in
//! crates/recant-energy/data. Each run's cache key carries both the
//! [`fingerprint`] of its deck's text and the fingerprint of its calibrated
//! model text ([`crate::lal2_chain_jobs::run_key`],
//! [`crate::bank_card_key::model_text`]), so a changed deck, corner card,
//! `dvtshift`, or `bsimcmg.osdi` is a new run. Each table records, in
//! `# decks:` lines, the topology-only fingerprint of every deck its rows
//! were read from (`LABEL=HASH`, 16 hex digits). A test
//! (crates/recant-spice/tests/spice/deck_record.rs) computes the current
//! decks' fingerprints without ngspice tools and compares them with the
//! record: a deck change makes the table a stale measurement until it is
//! measured again.
//!
//! A deck's text depends on its chain, its clocks, its wires and the
//! devices of the bench ([`crate::vdd_flavor::bench`]); it does not depend
//! on the corner, temperature, model cards, or `dvtshift` (those sit in the
//! deck's head, outside the `# decks:` fingerprint and inside the cache
//! key's `model` fingerprint). So a label names the deck and its pick, not
//! the condition:
//! - front: `DECK/FLAVOR/VDD/RAMP/WIRE/partK` ([`front`]);
//! - datapath: `prefix|rf/FLAVOR/VDD/RAMP/WIRE` ([`pick`]);
//! - restart: `PLAN/FLAVOR/VDD/RAMP` ([`restart`]), with the plan's label
//!   in `-` form.
//!
//! The devices: every bench takes its pair from the flavor's INVx1 extract
//! with one fin. The ASAP7 cells instantiate the flavor's models
//! ([`Flavor::models`]) at `L=2e-08` ([`cells`]; the committed LVT extract,
//! `tests/data/invx1_lvt_pex.sp`, shows the form), so the test needs no
//! tools.

use crate::asap7::Flavor;
use crate::clocks::Timing;
use crate::devices::{Device, Pair};
use crate::lal2_chain::Chain;
use crate::lal2_chain_jobs::{fingerprint, wiring};
use crate::lal2_chain_run::deck;
use crate::lal2_front_report::{Deck as FrontDeck, DeckRun, Point, decks};
use crate::lal2_prefix::{self as px, Pick};
use crate::lal2_prefix_report as px_report;
use crate::lal2_restart::Plan;
use crate::lal2_restart_report as rr;
use crate::lal2_rf as rf;
use crate::lal2_rf_report as rfr;
use crate::lal2_wire::Quantile;

/// The start of a record line.
pub const PREFIX: &str = "# decks:";

/// Labels per record line.
const PER_LINE: usize = 4;

/// The ASAP7 cells' gate length, m.
pub const GATE_LENGTH: f64 = 2e-8;

/// The pair of flavor `f` that every bench uses: the INVx1 cell's devices
/// with one fin.
pub fn cells(f: Flavor) -> Pair {
    let (n, p) = f.models();
    let d = |model: String| Device {
        model,
        l: GATE_LENGTH,
        nfin: 1,
    };
    Pair {
        nmos: d(n),
        pmos: d(p),
    }
}

/// The measured tables with a deck record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Table {
    /// `lal2_front.tsv` (#419).
    Front,
    /// `lal2_datapath.tsv` (#20).
    Datapath,
    /// `lal2_restart.tsv` (#301).
    Restart,
}

/// One deck a table's rows can be read from.
pub struct Run {
    /// Its label.
    pub label: String,
    /// The flavor (the bench's devices).
    pub flavor: Flavor,
    /// The chain.
    pub chain: Chain,
    /// The clocks.
    pub t: Timing,
    /// The wire.
    pub q: Quantile,
}

impl Run {
    /// The fingerprint of the deck with `pair`, as its run's cache key
    /// carries it.
    pub fn hash(&self, pair: &Pair) -> Result<u64, String> {
        let w = wiring(self.q)?;
        Ok(fingerprint(&deck(&self.chain, pair, &self.t, Some(&w))))
    }
}

fn at(p: &Pick) -> String {
    format!("{}/{}/{:e}", p.flavor.lib(), p.vdd, p.ramp)
}

/// The label of a front deck's part `k` at `p`.
pub fn front(d: FrontDeck, p: &Point, k: usize) -> String {
    format!("{}/{}/{}/part{k}", d.name(), at(&p.pick), p.q.name())
}

/// The label of a datapath unit's deck (`prefix` or `rf`) at `p` with `q`.
pub fn pick(unit: &str, p: &Pick, q: Quantile) -> String {
    format!("{unit}/{}/{}", at(p), q.name())
}

/// The label of a restart plan's deck at `p`.
pub fn restart(plan: &Plan, p: &Pick) -> String {
    let name = plan.label().replace(", ", "-").replace(' ', "-");
    format!("{name}/{}", at(p))
}

/// Every deck the writer of `table` can read rows from, by the code now.
pub fn runs(table: Table) -> Vec<Run> {
    runs_where(table, &|_| true)
}

/// The decks of `table` whose label `keep` takes; a front deck's chains
/// are built only if `keep` takes its label without the part
/// (`DECK/FLAVOR/VDD/RAMP/WIRE/`), once per pick and wire.
pub fn runs_where(table: Table, keep: &dyn Fn(&str) -> bool) -> Vec<Run> {
    let mut v = Vec::new();
    match table {
        Table::Front => {
            for d in decks() {
                let mut done: Vec<String> = Vec::new();
                for p in d.points() {
                    let stem = front(d, &p, 0).replace("part0", "");
                    if done.contains(&stem) || !keep(&stem) {
                        continue;
                    }
                    done.push(stem);
                    let t = Timing::new(p.pick.vdd, p.pick.ramp);
                    for (k, chain) in d.chains(&t).into_iter().enumerate() {
                        v.push(Run {
                            label: front(d, &p, k),
                            flavor: p.pick.flavor,
                            chain,
                            t,
                            q: p.q,
                        });
                    }
                }
            }
        }
        Table::Datapath => {
            for p in px::PICKS {
                for &q in p.wires {
                    v.push(Run {
                        label: pick("prefix", &p, q),
                        flavor: p.flavor,
                        chain: px::chain(&px::waves()),
                        t: Timing::new(p.vdd, p.ramp),
                        q,
                    });
                }
            }
            for p in rfr::picks() {
                let t = Timing::new(p.vdd, p.ramp);
                v.push(Run {
                    label: pick("rf", &p, rfr::WIRE),
                    flavor: p.flavor,
                    chain: rf::chain(&t),
                    t,
                    q: rfr::WIRE,
                });
            }
        }
        Table::Restart => {
            for p in rr::picks() {
                let t = Timing::new(p.vdd, p.ramp);
                for plan in [Plan::REFERENCE, Plan::CHOSEN] {
                    v.push(Run {
                        label: restart(&plan, &p),
                        flavor: p.flavor,
                        chain: plan.chain(&t),
                        t,
                        q: Quantile::Median,
                    });
                }
            }
        }
    }
    v
}

/// The labels of the front table's runs `rs`.
pub fn front_labels(rs: &[DeckRun]) -> Vec<String> {
    let mut v = Vec::new();
    for d in rs {
        v.extend((0..d.runs.len()).map(|k| front(d.deck, &d.at, k)));
    }
    v
}

/// The labels of the datapath table's runs.
pub fn datapath_labels(prefix: &[px_report::Run], rows: &[rfr::Run]) -> Vec<String> {
    let mut v: Vec<String> = prefix
        .iter()
        .map(|r| pick("prefix", &r.pick, r.q))
        .collect();
    v.extend(rows.iter().map(|r| pick("rf", &r.pick, rfr::WIRE)));
    v
}

/// The labels of the restart table's runs: each row's chosen run and the
/// reference it is read against ([`crate::lal2_restart_tsv::rows`]).
pub fn restart_labels(rs: &[rr::Run]) -> Vec<String> {
    let rows = rs.iter().filter(|r| r.plan == Plan::CHOSEN && !r.droop);
    let both = |r: &rr::Run| {
        [
            restart(&Plan::REFERENCE, &r.pick),
            restart(&Plan::CHOSEN, &r.pick),
        ]
    };
    rows.flat_map(both).collect()
}

/// The record lines of `labels` (each once, in order) of `table`, each
/// deck hashed with `pair`'s devices for its flavor (the decks on threads:
/// a deck's text is up to 2 MB).
pub fn lines(
    table: Table,
    labels: &[String],
    pair: &mut dyn FnMut(Flavor) -> Result<Pair, String>,
) -> Result<String, String> {
    let all = runs_where(table, &|stem| labels.iter().any(|l| l.starts_with(stem)));
    let mut todo: Vec<(&Run, Pair)> = Vec::new();
    let mut pairs: Vec<(Flavor, Pair)> = Vec::new();
    for l in labels {
        if todo.iter().any(|t| t.0.label == *l) {
            continue;
        }
        let r = all
            .iter()
            .find(|r| r.label == *l)
            .ok_or(format!("no deck {l}"))?;
        if !pairs.iter().any(|p| p.0 == r.flavor) {
            pairs.push((r.flavor, pair(r.flavor)?));
        }
        let p = pairs.iter().find(|p| p.0 == r.flavor).map(|p| p.1.clone());
        todo.push((r, p.expect("the flavor's pair")));
    }
    let hashes: Vec<Result<u64, String>> = std::thread::scope(|s| {
        let hs: Vec<_> = todo
            .iter()
            .map(|(r, p)| s.spawn(recant_meter::carry(move || r.hash(p))))
            .collect();
        hs.into_iter().map(|h| h.join().expect("a hash")).collect()
    });
    let mut entries = Vec::new();
    for ((r, _), h) in todo.iter().zip(hashes) {
        entries.push(format!("{}={:016x}", r.label, h?));
    }
    Ok(entries
        .chunks(PER_LINE)
        .map(|c| format!("{PREFIX} {}\n", c.join(" ")))
        .collect())
}

/// The `(label, hash)` pairs of the record lines of `text`.
pub fn parse(text: &str) -> Result<Vec<(String, String)>, String> {
    let mut out = Vec::new();
    for line in text.lines().filter_map(|l| l.strip_prefix(PREFIX)) {
        for e in line.split_whitespace() {
            let (l, h) = e.split_once('=').ok_or(format!("not LABEL=HASH: {e}"))?;
            out.push((l.to_string(), h.to_string()));
        }
    }
    Ok(out)
}
