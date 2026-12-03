//! The three decks of the slice (issues #1003, #1009), one chain and one deck
//! body of [`recant_spice::lal2_chain_run`] each, at the same clocks,
//! sources and `.nodeset`:
//! - **bare**: the chain's schematic devices, rails metered per unit;
//! - **wired**: the same with #17's wires ([`Wiring`]);
//! - **post-layout**: the devices LVS extracted from the slice (192 FETs a
//!   bit row), each on the stage whose cell holds it ([`Slice::stage_at`]),
//!   the extracted C of every net ([`crate::extract`]) with each net's R
//!   ([`crate::resist`]) and its M4 and M5 channel, once a net
//!   ([`crate::ladder::wire_rc`]), and the
//!   grid's π-ladders ([`crate::ladder`]) from ideal φ/č sources at the
//!   spine ports to the units' tap nodes ([`post`]).
//!
//! **Meters.** Each unit's devices take its rails on its own tap nodes
//! (`<rail>_<unit>`), as in the bare deck; in the post-layout deck each
//! tap node is joined (0 V) to its grid tap, and each grid net has one
//! meter, at its spine port, before its whole ladder: the run's rail
//! account then holds the grid (a meter per unit behind the ladder would
//! leave the ladder's C, 28 fF against the cells' few fF, outside every
//! meter, and its reactive energy's integration residue above the chain
//! run's tap tolerance). The grid nets' energy is booked on the first
//! stage each reaches ([`Post::meters`]); the report reads totals only.
//! The in-cell C of a grid net sits on its cells' tap nodes (split evenly
//! over them, couplings by the cells both nets reach).

use std::collections::BTreeMap;

use recant_spice::clocks::Timing;
use recant_spice::devices::Pair;
use recant_spice::energy::Table;
use recant_spice::lal2_chain::{Chain, Wiring};
use recant_spice::lal2_chain_run::{CHAIN_CYCLE, Outcome, check, deck, deck_text, tmax, vectors};
use recant_spice::s2lal_sweep::Bench;
use recant_spice::{ngspice, s2lal_checks, s2lal_tran};

use crate::extract::{Model, Parasitics, is_rail};
use crate::geometry::Geometry;
use crate::ladder::{self, Ladder, port, tap_node};
use crate::resist::{self, Sheet};
use crate::rules::Rules;
use crate::slice::Slice;

/// The post-layout netlist and what it is made of.
#[derive(Debug, Clone)]
pub struct Post {
    /// The netlist: devices, R, C, meters, ladders.
    pub text: String,
    /// The extracted C of every net (in-cell, M1–M3), farads.
    pub incell: BTreeMap<String, f64>,
    /// The resistance of every signal net (in-cell and M4), ohms.
    pub r: BTreeMap<String, f64>,
    /// Each stage wire's M4 (R ohms, C farads).
    pub wires: BTreeMap<String, (f64, f64)>,
    /// The grid nets' ladders.
    pub ladders: Vec<Ladder>,
    /// The spine meters, as chain taps: (unit, rail, meter).
    pub meters: Vec<(String, String, String)>,
}

/// The grid nets of `s`, each with the cells its drops are in.
pub fn grid_nets(s: &Slice) -> BTreeMap<String, Vec<usize>> {
    let mut m: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for j in 0..s.grid.lanes.len() {
        if let Some(n) = s.grid.grid_net(j) {
            let cells = s.grid.drops.iter().filter(|d| d.net == n).map(|d| d.cell);
            m.insert(n.to_string(), cells.collect());
        }
    }
    m
}

/// `p` with each grid net's C behind its cells' tap nodes (module notes).
fn relocate(
    s: &Slice,
    p: &Parasitics,
    grid: &BTreeMap<String, Vec<usize>>,
    net_cells: &BTreeMap<String, Vec<usize>>,
) -> Parasitics {
    let tap = |n: &str, k: usize| s.stages[k].tap(n);
    let cells = |n: &str| grid.get(n).cloned();
    let local = |ks: &[usize], other: &str| -> Vec<usize> {
        let Some(os) = net_cells.get(other) else {
            return ks.to_vec();
        };
        let both: Vec<usize> = ks.iter().filter(|k| os.contains(k)).copied().collect();
        if both.is_empty() { ks.to_vec() } else { both }
    };
    let mut out = Parasitics::default();
    let mut add = |a: String, b: Option<String>, c: f64| match b {
        None => *out.ground.entry(a).or_insert(0.0) += c,
        Some(b) => *out.coupling.entry((a, b)).or_insert(0.0) += c,
    };
    for (n, c) in &p.ground {
        match cells(n) {
            Some(ks) => ks
                .iter()
                .for_each(|k| add(tap(n, *k), None, c / ks.len() as f64)),
            None => add(n.clone(), None, *c),
        }
    }
    for ((a, b), c) in &p.coupling {
        let pairs: Vec<(String, String)> = match (cells(a), cells(b)) {
            (None, None) => vec![(a.clone(), b.clone())],
            (Some(ka), None) => local(&ka, b)
                .into_iter()
                .map(|k| (tap(a, k), b.clone()))
                .collect(),
            (None, Some(kb)) => local(&kb, a)
                .into_iter()
                .map(|k| (a.clone(), tap(b, k)))
                .collect(),
            (Some(ka), Some(kb)) => {
                let both: Vec<usize> = ka.iter().filter(|k| kb.contains(k)).copied().collect();
                let near = |k: usize| {
                    kb.iter()
                        .min_by_key(|j| j.abs_diff(k))
                        .copied()
                        .unwrap_or(k)
                };
                match both.is_empty() {
                    false => both.iter().map(|k| (tap(a, *k), tap(b, *k))).collect(),
                    true => ka.iter().map(|k| (tap(a, *k), tap(b, near(*k)))).collect(),
                }
            }
        };
        let n = pairs.len() as f64;
        for (x, y) in pairs {
            add(x, Some(y), c / n);
        }
    }
    out
}

/// The post-layout netlist of `s` from its LVS geometry `geo` (nets named
/// as the schematic's), the extraction `model`, and the bare chain's
/// meters `taps` (`(unit, rail, meter)`, [`recant_spice::lal2_chain::Built::taps`]).
pub fn post(
    r: &Rules,
    s: &Slice,
    geo: &Geometry,
    model: &Model,
    taps: &[(String, String, String)],
) -> Result<Post, String> {
    let grid = grid_nets(s);
    let mut p = model.extract(geo);
    let incell = p.total();
    let mut wires = BTreeMap::new();
    for n in (s.grid.lanes.iter().flat_map(|l| &l.nets)).filter(|n| !grid.contains_key(*n)) {
        if wires.contains_key(n) || !s.grid.drops.iter().any(|d| d.net == *n) {
            continue;
        }
        let (wr, wc) = ladder::wire_rc(r, &s.grid, n)?;
        *p.ground.entry(n.clone()).or_insert(0.0) += wc;
        wires.insert(n.clone(), (wr, wc));
    }
    let mut net_cells: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    let mut dev = geo.clone();
    for d in &mut dev.devices {
        let k = (s.stage_at(r, d.x, d.y))
            .ok_or(format!("device at ({:.4}, {:.4}) µm: in no cell", d.x, d.y))?;
        for n in [&mut d.s, &mut d.g, &mut d.d] {
            if grid.contains_key(n.as_str()) {
                *n = s.stages[k].tap(n);
            } else {
                let cs = net_cells.entry(n.clone()).or_default();
                if !cs.contains(&k) {
                    cs.push(k);
                }
            }
        }
    }
    let p = relocate(s, &p, &grid, &net_cells);
    let sheet = Sheet::new(r);
    let mut rs = BTreeMap::new();
    let mut branch = BTreeMap::new();
    for n in geo.nets().iter().filter(|n| !is_rail(n)) {
        let net_r = sheet.net_r(geo, n);
        match grid.get(n) {
            Some(ks) => {
                for k in ks {
                    let t = s.stages[*k].tap(n);
                    let m = Sheet::terminals(&dev, &t, true) as f64;
                    branch.insert(t, net_r / ks.len() as f64 / m);
                }
            }
            None => {
                let total = net_r + wires.get(n).map_or(0.0, |w| w.0);
                let m = Sheet::terminals(&dev, n, s.schematic.is_port(n)) as f64;
                branch.insert(n.clone(), total / m);
                rs.insert(n.clone(), total);
            }
        }
    }
    let fin_um = r.dbu.nm(r.fin_w_per_fin) * 1e-3;
    let mut text = resist::netlist(&dev, &p, &branch, fin_um);
    for (unit, rail, meter) in taps {
        let k = (s.stages.iter().position(|x| x.name == *unit))
            .ok_or(format!("meter {meter}: no stage {unit}"))?;
        text += &format!("{meter} {} {rail}_{unit} 0\n", tap_node(rail, k));
    }
    let ladders: Vec<Ladder> = (grid.keys())
        .map(|n| ladder::ladder(r, &s.grid, n))
        .collect::<Result<_, _>>()?;
    let mut meters = Vec::new();
    for l in &ladders {
        let unit = (grid.get(&l.net).and_then(|ks| ks.first()))
            .map(|k| s.stages[*k].name.clone())
            .ok_or(format!("{}: no cell", l.net))?;
        let m = format!("vg_{}", l.net);
        text += &format!("{m} {} {} 0\n", l.net, port(&l.net));
        text += &l.netlist();
        meters.push((unit, l.net.clone(), m));
    }
    Ok(Post {
        text,
        incell,
        r: rs,
        wires,
        ladders,
        meters,
    })
}

/// The post-layout deck body: the bare deck's sources and `.nodeset`
/// around the netlist `text`.
pub fn post_deck(chain: &Chain, pair: &Pair, t: &Timing, text: &str) -> String {
    let b = chain.build(pair, None);
    let ns = chain.nodeset(t, &b);
    deck_text(
        t,
        chain.waves(),
        false,
        chain.sources(t, chain.waves()),
        text,
        &ns,
    )
}

/// The bare, wired and post-layout deck bodies.
pub fn decks(chain: &Chain, pair: &Pair, t: &Timing, w: &Wiring, post: &str) -> [String; 3] {
    [
        deck(chain, pair, t, None),
        deck(chain, pair, t, Some(w)),
        post_deck(chain, pair, t, post),
    ]
}

/// Run the deck `body` of `chain` (metered as the bare or the `wiring`
/// deck, or by `meters` instead) on `b` at `t`: the chain run's checks
/// and energy ([`recant_spice::lal2_chain_run::check`]) and the waveform.
pub fn simulate(
    b: &Bench,
    t: &Timing,
    (chain, wiring): (&Chain, Option<&Wiring>),
    meters: Option<&[(String, String, String)]>,
    body: &str,
) -> Result<(Outcome, Table), String> {
    let cycles = chain.waves();
    let mut built = chain.build(&b.setup.pair, wiring);
    if let Some(m) = meters {
        built.taps = m.to_vec();
    }
    let v = vectors(chain, t, &built.taps);
    let tstop = cycles as f64 * t.cycle();
    let title = format!("2LAL slice at {} V, ramp {:e} s", t.vdd, t.ramp);
    let bytes = ngspice::RUN.max(cycles as u64 * CHAIN_CYCLE);
    let tab = ngspice::sized_by_default(bytes, || {
        s2lal_tran::transient(
            b.tools(),
            &title,
            b.setup.temp,
            t.vdd,
            body,
            tstop,
            tmax(t),
            &v,
        )
    })?;
    s2lal_checks::rails(&tab, t, cycles)?;
    let o = check(&tab, t, chain, &built)?;
    Ok((o, tab))
}
