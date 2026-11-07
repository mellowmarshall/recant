//! The run and report of the #16 pick rule with the #17 stage wires (issue
//! #20; the rule and search are [`crate::vdd_flavor_wire`]).

use std::fmt::Write as _;
use std::path::Path;

use crate::lal2_ring_report;
use crate::lal2_wire::Quantile;
use crate::lal2_wire_report::{NETS, TAU};
use crate::s2lal::Cell;
use crate::s2lal_cache::Cache;
use crate::vdd_flavor::{Cond, FLAVORS};
use crate::vdd_flavor_pick::{self as pick, MARGIN, PICK_RAMPS, Pick};
use crate::vdd_flavor_runs::Log;
use crate::vdd_flavor_wire::{self as vw, Bound, CANDIDATES, Ctx, Search, Sets, WireOpt};
use crate::vdd_flavor_wire_probe::{self as probe, FullRule, Longest};
use crate::wire_nets;
use crate::wire_preset;

/// The wires searched, the dominating one first ([`Bound`]).
pub const WIRES: [Quantile; 2] = [Quantile::P90, Quantile::Median];

/// The probes at one pick.
#[derive(Debug, Clone, PartialEq)]
pub struct Probes {
    /// The search the pick came from (index into [`WirePicks::searches`]).
    pub search: usize,
    /// The maximum-wire search.
    pub longest: Longest,
    /// The coupling probe: factor, within limits, worst fraction of the
    /// limit.
    pub coupling: (f64, bool, f64),
    /// The whole rule with the longest passing wire and with the coupling
    /// factor, where a binding run was chosen from a bound
    /// ([`probe::chosen_from_bounds`]).
    pub full: Vec<FullRule>,
}

/// A whole-rule probe ([`probe::full_rule`]) at a pick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FullProbe {
    /// With the longest passing wire of the maximum-wire search.
    Length,
    /// With the coupling factor on the pick's own wire.
    Coupling,
}

impl FullProbe {
    /// Both.
    pub const ALL: [FullProbe; 2] = [FullProbe::Length, FullProbe::Coupling];

    /// The probe's wire at the pick of wire `o`.
    pub fn wire(self, o: WireOpt, longest: &Longest, coupling: f64) -> WireOpt {
        match self {
            FullProbe::Length => WireOpt {
                length: longest.pass,
                ..o
            },
            FullProbe::Coupling => WireOpt { coupling, ..o },
        }
    }
}

/// Everything the report shows.
#[derive(Debug)]
pub struct WirePicks {
    /// The #16 picks without wires, per ramp of [`PICK_RAMPS`].
    pub nowire: Vec<(f64, Option<Pick>)>,
    /// The searches, per ramp and wire.
    pub searches: Vec<Search>,
    /// The probes at each distinct pick.
    pub probes: Vec<Probes>,
    /// The wired runs.
    pub sets: Sets,
    /// The net summary (wire lengths).
    pub rows: Vec<wire_nets::Row>,
}

/// Run the rule with wires at the ramps `ramps` (of [`PICK_RAMPS`]) and
/// the whole-rule probes `full` where they apply, the #16 results and
/// benches from the cache `vf` (read only), the wired runs through `cache`.
pub fn run_all(
    tools: &Path,
    vf: &mut Cache,
    cache: &mut Cache,
    (ramps, full): (&[f64], &[FullProbe]),
    log: Log,
) -> Result<WirePicks, String> {
    let nowire = lal2_ring_report::picks(tools, vf, log)?;
    let rows = wire_nets::parse(NETS)?;
    let row = wire_preset::tau_row(TAU)?;
    let ctx = Ctx::new(tools, vf, &FLAVORS, row, rows.clone())?;
    let mut sets = Sets::default();
    let mut out = WirePicks {
        nowire: Vec::new(),
        searches: Vec::new(),
        probes: Vec::new(),
        sets: Sets::default(),
        rows,
    };
    for ramp in PICK_RAMPS.into_iter().filter(|r| ramps.contains(r)) {
        out.nowire.push((ramp, pick::datapath(&nowire, ramp)));
        for q in WIRES {
            let o = WireOpt::of(q);
            let s = vw::search(&ctx, cache, &mut sets, &nowire, o, ramp, log)?;
            let seen = out.searches.iter().any(|x| {
                x.ramp == ramp
                    && x.pick.map(|p| (p.flavor, p.vdd)) == s.pick.map(|p| (p.flavor, p.vdd))
            });
            out.searches.push(s.clone());
            let Some(p) = s.pick.filter(|_| !seen) else {
                continue;
            };
            let longest = probe::max_length(&ctx, cache, &mut sets, (o, p, ramp), log)?;
            let coupling = probe::coupling(&ctx, cache, &mut sets, (o, p, ramp), log)?;
            let mut fr = Vec::new();
            if probe::chosen_from_bounds(&sets, o, p, ramp) {
                for f in full {
                    let w = f.wire(o, &longest, coupling.0);
                    fr.push(probe::full_rule(&ctx, cache, &mut sets, (p, ramp), w, log)?);
                }
            }
            out.probes.push(Probes {
                search: out.searches.len() - 1,
                longest,
                coupling,
                full: fr,
            });
        }
    }
    out.sets = sets;
    Ok(out)
}

/// The worst finished [`Bound::used`] of `cells` at (`p`, `vdd`, `ramp`)
/// and where (`, partial` when some runs were not made); with `own`, the
/// own runs only (no bounds).
fn worst_at(b: Bound, own: bool, p: &Pick, vdd: f64, ramp: f64) -> (f64, String) {
    let cells = &pick::DATAPATH_CELLS;
    let mut out = (f64::NEG_INFINITY, String::from("—"));
    let mut partial = false;
    for &cell in cells {
        for c in Cond::all() {
            let w = (cell, p.flavor, c, vdd, ramp);
            let u = match b.0.run(b.1, w) {
                Some(r) => pick::used(Some(r)),
                None if own => f64::INFINITY,
                None => b.used(w),
            };
            if !u.is_finite() {
                partial = true;
            } else if u > out.0 {
                let bound = if b.0.run(b.1, w).is_none() {
                    ", p90 bound"
                } else {
                    ""
                };
                out = (u, format!("{}, {}{bound}", cell.name(), c.label()));
            }
        }
    }
    if partial {
        out.1 += ", partial";
    }
    out
}

fn pct(x: f64) -> String {
    if x.is_finite() {
        format!("{:.0}", 100.0 * x)
    } else {
        "not run".into()
    }
}

fn point(p: &Pick) -> String {
    format!("{} {:.2} V", p.flavor.lib(), p.vdd)
}

fn mhz(ramp: f64) -> String {
    format!(
        "{:.0} MHz",
        1e-6 / crate::clocks::Timing::new(0.7, ramp).cycle()
    )
}

/// The wired runs that could not finish (tool errors).
pub fn errors(x: &WirePicks) -> usize {
    x.sets
        .sets
        .iter()
        .flat_map(|s| &s.1.runs)
        .filter(|r| r.error.is_some())
        .count()
}

/// The markdown report.
pub fn render(x: &WirePicks) -> String {
    let mut s = String::new();
    let cells: Vec<&str> = pick::DATAPATH_CELLS.iter().map(|c| c.name()).collect();
    let _ = writeln!(
        s,
        "# The #16 pick rule with the #17 stage wires (issue #20)\n\n\
         Real ngspice runs: the 2LAL cells ({}) on the #16 bench, trapezoid clocks, each output \
         with its stage wire (π model) and the in-cell extracted C at the near end, every check at \
         the far end. Rule: every cell within {:.0}% of the tolerances at every corner and \
         temperature (15 pairs), and within the plain tolerances one supply step lower (the droop \
         step); objective: the buffer's energy per operation at TT 25 °C, wire included. \
         Candidates: the points that pass the #16 grid without wires (a wire only adds load), \
         ranked by their wired energy, up to all {CANDIDATES} per clock and wire. Entries: % of the \
         tolerance (the margin is 50; the droop step's limit 100). Median entries without their \
         own run are bounded by the p90 run (more R and C).\n",
        cells.join(", "),
        100.0 * MARGIN
    );
    let _ = writeln!(
        s,
        "## Picks\n\n| clock | #16 pick, no wire | wire | pick | E/op TT 25 °C (aJ) | worst margin used (where) | droop step (where) |\n|---|---|---|---|---|---|---|"
    );
    for sr in &x.searches {
        let nw = x
            .nowire
            .iter()
            .find(|n| n.0 == sr.ramp)
            .and_then(|n| n.1)
            .map_or("—".into(), |p| {
                format!("{} ({:.2} aJ)", point(&p), p.energy * 1e18)
            });
        let b = Bound(&x.sets, sr.opt);
        let row = match &sr.pick {
            Some(p) => {
                let (u, at) = worst_at(b, false, p, p.vdd, sr.ramp);
                let lo = pick::below(p.vdd).unwrap_or(p.vdd);
                let (d, dat) = worst_at(b, false, p, lo, sr.ramp);
                format!(
                    "**{}** | {:.2} | {} ({at}) | {} ({dat}, {lo:.2} V)",
                    point(p),
                    p.energy * 1e18,
                    pct(u),
                    pct(d)
                )
            }
            None => "none passes | — | — | —".into(),
        };
        let _ = writeln!(
            s,
            "| {} | {nw} | {} | {row} |",
            mhz(sr.ramp),
            sr.opt.q.name()
        );
    }
    let _ = writeln!(
        s,
        "\n## Maximum stage wire per pick\n\nThe binding runs of each pick (per cell, the worst \
         condition at the point and at the droop step) run again with the output wire's R and C \
         times a length factor: doubling until one fails, then geometric bisection. Length: the \
         2LAL output wire, µm (the buffer's mapping / the AND's, which the latch and CSWAP also \
         use).\n\n| clock | wire | pick | longest passing factor | first failing factor | longest wire (µm, buffer / AND) | tried (factor: worst fraction of the limit) |\n|---|---|---|---|---|---|---|"
    );
    for pr in &x.probes {
        let sr = &x.searches[pr.search];
        let Some(p) = sr.pick else { continue };
        let l = &pr.longest;
        let um = |cell| {
            vw::length_um(
                cell,
                WireOpt {
                    length: l.pass,
                    ..sr.opt
                },
                &x.rows,
            )
            .map_or("—".into(), |v| format!("{v:.2}"))
        };
        let tried: Vec<String> = l
            .tried
            .iter()
            .map(|(k, w)| format!("{k}: {w:.3}"))
            .collect();
        let _ = writeln!(
            s,
            "| {} | {} | {} | {} | {} | {} / {} | {} |",
            mhz(sr.ramp),
            sr.opt.q.name(),
            point(&p),
            l.pass,
            l.fail.map_or("none tried".into(), |f| f.to_string()),
            um(Cell::Buffer),
            um(Cell::And),
            tried.join(", ")
        );
    }
    let _ = writeln!(
        s,
        "\n## Coupling\n\nThe same binding runs with the output wire's C times 1 + the stage \
         nets' coupling share (an opposite-moving neighbour on every coupled side; quiet \
         neighbours are the runs above).\n\n| clock | wire | pick | C factor | worst fraction of the limit | within |\n|---|---|---|---|---|---|"
    );
    for pr in &x.probes {
        let sr = &x.searches[pr.search];
        let Some(p) = sr.pick else { continue };
        let (k, ok, w) = pr.coupling;
        let yes = if ok { "yes" } else { "NO" };
        let _ = writeln!(
            s,
            "| {} | {} | {} | {k:.3} | {w:.3} | {yes} |",
            mhz(sr.ramp),
            sr.opt.q.name(),
            point(&p)
        );
    }
    let _ = writeln!(
        s,
        "\n## The whole rule at the probed wires\n\nWhere a binding run above was chosen \
         from a p90-bound value, every cell at every condition, at the point and at the droop \
         step, runs again with the probe's wire (own runs only). Elsewhere the probes are the \
         binding runs only.\n\n| clock | wire | pick | probe | runs | worst fraction of the limit (where) | within |\n|---|---|---|---|---|---|---|"
    );
    for pr in &x.probes {
        let sr = &x.searches[pr.search];
        let Some(p) = sr.pick else { continue };
        for f in &pr.full {
            let yes = if f.passes() { "yes" } else { "NO" };
            let _ = writeln!(
                s,
                "| {} | {} | {} | {} | {} | {:.3} ({}) | {yes} |",
                mhz(sr.ramp),
                sr.opt.q.name(),
                point(&p),
                f.probe.tag(),
                f.runs,
                f.worst,
                f.at
            );
        }
    }
    let _ = writeln!(
        s,
        "\n## Candidates tried\n\n| clock | wire | candidate | wired E/op TT 25 °C (aJ) | worst margin used (where) | droop step (where) |\n|---|---|---|---|---|---|"
    );
    for sr in &x.searches {
        let b = Bound(&x.sets, sr.opt);
        for t in &sr.tried {
            let Some(p) = t.pick() else {
                let e = t
                    .energy
                    .as_ref()
                    .err()
                    .map_or("", |e| e.lines().next().unwrap_or(""));
                let _ = writeln!(
                    s,
                    "| {} | {} | {} {:.2} V | no result: {e} | — | — |",
                    mhz(sr.ramp),
                    sr.opt.q.name(),
                    t.flavor.lib(),
                    t.vdd
                );
                continue;
            };
            // a rejected candidate shows its own runs (the cause), the pick
            // its bounded worst
            let own = sr.pick != Some(p);
            let (u, at) = worst_at(b, own, &p, p.vdd, sr.ramp);
            let lo = pick::below(p.vdd).unwrap_or(p.vdd);
            let (d, dat) = worst_at(b, own, &p, lo, sr.ramp);
            let _ = writeln!(
                s,
                "| {} | {} | {} | {:.2} | {} ({at}) | {} ({dat}) |",
                mhz(sr.ramp),
                sr.opt.q.name(),
                point(&p),
                p.energy * 1e18,
                pct(u),
                pct(d)
            );
        }
    }
    let n: usize = x.sets.sets.iter().map(|s| s.1.runs.len()).sum();
    let errs = errors(x);
    let _ = writeln!(
        s,
        "\nWired runs: {n} (could not finish: {errs}). `not run`: the search stopped at an earlier \
         run beyond its limit."
    );
    s
}
