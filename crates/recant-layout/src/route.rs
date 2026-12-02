//! Routing: an M2 track for every net and a side for every gate contact,
//! found by a depth-first search that rejects any shape too close to
//! another (the conservative spacing model of [`crate::shapes`]) or
//! touching another net's shape on the same layer.
//!
//! Every source/drain region of a net is accessed when the net is a port,
//! has a gate, or has more than one region; ground regions of the NMOS row
//! go to the VSS rail through their LISD instead (as INVx1), and supply
//! regions of the PMOS row to the VDD rail. A gate stripe gets one access
//! per part ([`Half`]): one when its NMOS and PMOS share the gate net (or
//! one of them is absent), one per half otherwise.

use std::collections::BTreeMap;

use crate::negotiate::{Negotiation, Sweep};
use crate::place::{Band, Plan, Row};
use crate::schematic::{Schematic, VDD, VSS};
use crate::search::{Board, Lay, Mode, Models, Search};
use crate::shapes::Rect;
use crate::template::{AccessShapes, Half, Side, Site, Stack, Template};

/// One routed access.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Access {
    /// Its net.
    pub net: String,
    /// Where it lands.
    pub site: Site,
    /// The side of a gate contact (unused for source/drain).
    pub side: Side,
    /// Its shapes.
    pub shapes: AccessShapes,
}

impl Access {
    /// The centre of its M2 track.
    pub fn track(&self) -> i64 {
        (self.shapes.v1.y0 + self.shapes.v1.y1) / 2
    }

    /// The x of its V1.
    pub fn x(&self) -> i64 {
        (self.shapes.v1.x0 + self.shapes.v1.x1) / 2
    }
}

/// A net's M3 bridge: the M3 strip and the V2s joining it to each of the
/// net's M2 segments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bridge {
    /// The M3 strip.
    pub m3: Rect,
    /// One V2 per M2 segment.
    pub v2: Vec<Rect>,
}

/// The routing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Routing {
    /// Every access.
    pub accesses: Vec<Access>,
    /// Each net's M2 segments (one per track it uses).
    pub segments: BTreeMap<String, Vec<Rect>>,
    /// The bridges of nets on more than one track.
    pub bridges: BTreeMap<String, Vec<Bridge>>,
    /// Source/drain regions tied to a rail: (band, row, boundary).
    pub rail_ties: Vec<Tie>,
    /// The router's work spent finding it ([`route_with`]).
    pub work: u64,
}

/// A source/drain region tied to its row's rail: band, row, boundary.
pub type Tie = (Band, Row, usize);

/// The rail a row's ties reach.
pub fn rail_of(row: Row) -> &'static str {
    match row {
        Row::N => VSS,
        Row::P => VDD,
    }
}

/// Whether stripe `c` of `band` is cut: its NMOS and PMOS gates differ.
pub fn cut(plan: &Plan, band: Band, c: usize) -> bool {
    let (n, p) = (plan.row(band, Row::N), plan.row(band, Row::P));
    matches!((&n[c], &p[c]), (Some(a), Some(b)) if a.gate != b.gate)
}

/// The access sites of each net.
pub type Sites = BTreeMap<String, Vec<Site>>;

/// The access sites of every net (rail nets excluded), and the rail ties.
pub fn sites(s: &Schematic, plan: &Plan) -> (Sites, Vec<Tie>) {
    let mut out: BTreeMap<String, Vec<Site>> = BTreeMap::new();
    let mut ties = Vec::new();
    let gate_nets: Vec<&str> = s.fets.iter().map(|f| f.g.as_str()).collect();
    for band in plan.bands() {
        for row in [Row::N, Row::P] {
            for k in 0..=plan.cols() {
                let Some(net) = plan.sd(band, row, k) else {
                    continue;
                };
                if net == rail_of(row) {
                    ties.push((band, row, k));
                    continue;
                }
                if s.is_port(net) || plan.regions(net) > 1 || gate_nets.contains(&net) {
                    let at = Site::Sd(band, row, k);
                    out.entry(net.to_string()).or_default().push(at);
                }
            }
        }
        for c in 0..plan.cols() {
            let (n, p) = (&plan.row(band, Row::N)[c], &plan.row(band, Row::P)[c]);
            if cut(plan, band, c) {
                for (d, half) in [(n, Half::N), (p, Half::P)] {
                    let g = &d.as_ref().expect("cut stripe has both").gate;
                    let at = Site::Gate(band, c, half);
                    out.entry(g.clone()).or_default().push(at);
                }
            } else if let Some(d) = n.as_ref().or(p.as_ref()) {
                let at = Site::Gate(band, c, Half::Whole);
                out.entry(d.gate.clone()).or_default().push(at);
            }
        }
    }
    (out, ties)
}

/// The searches, in order: the nearest 5 tracks of each access (it routes
/// the AND and the OR in 2 rows), then 8 (the CSWAP in 3 rows; 5 do not),
/// then every track (a placed cell's gate contacts above its PMOS band).
/// Each gives up past its step bound.
pub const SEARCHES: [Mode; 3] = [
    Mode {
        tracks: 5,
        steps: 200_000,
    },
    Mode {
        tracks: 8,
        steps: 200_000,
    },
    Mode {
        tracks: usize::MAX,
        steps: 200_000,
    },
];

/// The most nets that cross one source/drain boundary: those with an
/// access on each side of it. Only M2 runs across columns for a signal
/// net (M1 strips and M3 bridges are vertical; a LIG spans its gate column
/// and half of the source/drain column beside it, reaching a boundary line
/// without crossing it), so each such net needs its own track there: no
/// routing exists in fewer.
pub fn crossing(sites: &Sites) -> usize {
    let spans: Vec<(usize, usize)> = sites
        .values()
        .map(|v| {
            let p = v.iter().map(position);
            (p.clone().min().unwrap_or(0), p.max().unwrap_or(0))
        })
        .collect();
    let last = spans.iter().map(|s| s.1).max().unwrap_or(0);
    (0..=last / 2)
        .map(|k| {
            spans
                .iter()
                .filter(|(lo, hi)| *lo < 2 * k && 2 * k < *hi)
                .count()
        })
        .max()
        .unwrap_or(0)
}

fn position(s: &Site) -> usize {
    match s {
        Site::Sd(_, _, k) => 2 * k,
        Site::Gate(_, c, _) => 2 * c + 1,
    }
}

/// Route `s` placed as `plan`, cell width `w` (database units), with the
/// first of [`SEARCHES`] that finds a routing, else, for a placed cell, a
/// negotiated one ([`crate::negotiate`]); none when more nets cross
/// one boundary than the cell has tracks ([`crossing`]).
pub fn route(t: &Template, s: &Schematic, plan: &Plan, w: i64) -> Result<Routing, String> {
    route_with(t, s, plan, w, &SEARCHES)
}

/// [`route`] with the depth-first `searches` given (none: a placed cell
/// goes straight to the negotiation). Its work, every search step and
/// negotiation try, is charged once as [`recant_meter::Unit::Route`] and
/// kept as the routing's [`Routing::work`].
pub fn route_with(
    t: &Template,
    s: &Schematic,
    plan: &Plan,
    w: i64,
    searches: &[Mode],
) -> Result<Routing, String> {
    route_in(t, s, plan, w, searches, false)
}

pub(crate) fn route_compact(
    t: &Template,
    s: &Schematic,
    plan: &Plan,
    w: i64,
) -> Result<Routing, String> {
    route_in(t, s, plan, w, &[], true)
}

fn route_in(
    t: &Template,
    s: &Schematic,
    plan: &Plan,
    w: i64,
    searches: &[Mode],
    left_to_right: bool,
) -> Result<Routing, String> {
    let mut work = 0;
    let out = attempt(t, s, plan, w, searches, left_to_right, &mut work);
    recant_meter::charge(recant_meter::Unit::Route, work);
    out.map(|r| Routing { work, ..r })
}

/// [`route_with`], adding its work to `work`.
fn attempt(
    t: &Template,
    s: &Schematic,
    plan: &Plan,
    w: i64,
    searches: &[Mode],
    left_to_right: bool,
    work: &mut u64,
) -> Result<Routing, String> {
    let r = &t.r;
    let models = Models::new(t);
    let (sites, ties) = sites(s, plan);
    let (need, have) = (crossing(&sites), t.tracks().len());
    if need > have {
        return Err(format!(
            "{}: {need} nets cross one column, {have} tracks",
            s.name
        ));
    }
    let mut nets: Vec<(String, Vec<Site>)> = sites.into_iter().collect();
    nets.sort_by_key(|(n, v)| (std::cmp::Reverse(v.len()), n.clone()));
    if left_to_right {
        nets.sort_by_key(|(_, v)| v.iter().map(position).min());
    }
    // the rails' index: past every routed net ([`sites`] never gives a
    // rail net a site: rail regions are ties, and no gate is a rail; the
    // test `no_rail_is_routed` holds it)
    let rail = |net: &str| nets.len() + usize::from(net == VDD);
    let mut base = Board::default();
    // the M1 rails, and the M2 followpins the power grid draws over them
    for (y, net) in t.rails() {
        base.put(Lay::M1, rail(net), t.rail(y, w));
        base.put(Lay::M2, rail(net), t.followpin(y, w));
    }
    // a middle cut reaches past its stripe, where a neighbour's LIG may
    // sit (LIG.GCUT.S.11)
    for band in plan.bands() {
        for c in (0..plan.cols()).filter(|c| cut(plan, band, *c)) {
            base.put(Lay::Gcut, rail(VSS), t.mid_cut_at(band, c));
        }
    }
    for &(band, row, k) in &ties {
        let v0 = Rect::square(t.x_sd(k), t.tie_y(row) + t.lift(band), r.v0_w);
        base.put(Lay::V0, rail(rail_of(row)), v0);
    }
    let mut tried = Vec::new();
    let n = t.tracks().len();
    for (k, mode) in searches.iter().copied().enumerate() {
        // a search no wider than the cell's tracks repeats the one before
        if k > 0 && searches[k - 1].tracks.min(n) == mode.tracks.min(n) {
            continue;
        }
        let mut search = Search {
            t,
            models: &models,
            nets: &nets,
            tracks: t.tracks(),
            mode,
            steps: 0,
            deepest: 0,
            accesses: Vec::new(),
            segments: BTreeMap::new(),
            bridges: BTreeMap::new(),
        };
        let found = search.net(0, &mut base.clone());
        *work += search.steps as u64;
        if found {
            return Ok(Routing {
                accesses: search.accesses,
                segments: search.segments,
                bridges: search.bridges,
                rail_ties: ties,
                work: 0,
            });
        }
        tried.push(format!(
            "{} tracks: {} steps, {} of {} nets, not {}",
            if mode.tracks >= n {
                format!("all {n}")
            } else {
                mode.tracks.to_string()
            },
            search.steps,
            search.deepest,
            nets.len(),
            nets[search.deepest.min(nets.len() - 1)].0
        ));
    }
    // a placed cell's nets cross rails no M1 crosses: negotiate their
    // bridges (a tall cell keeps the search's routing or none)
    if t.stack != Stack::Tall {
        let ports: Vec<bool> = nets.iter().map(|(n, _)| s.is_port(n)).collect();
        let negotiation = Negotiation {
            t,
            models: &models,
            nets: &nets,
            ports: &ports,
            base: &base,
        };
        let proposed = if left_to_right {
            negotiation.negotiate(Sweep::Clashing, work)
        } else {
            negotiation.route(work)
        };
        match proposed {
            Ok((accesses, segments, bridges)) => {
                return Ok(Routing {
                    accesses,
                    segments,
                    bridges,
                    rail_ties: ties,
                    work: 0,
                });
            }
            Err(e) => tried.push(e),
        }
    }
    Err(format!(
        "{}: no routing on {} tracks ({})",
        s.name,
        t.tracks().len(),
        tried.join(", ")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rules::Rules;
    use recant_spice::asap7::Flavor;
    use recant_spice::s2lal::Cell;

    /// The search's rail indices (past every routed net) assume no rail
    /// net is routed: no cell gives a rail net an access site.
    #[test]
    fn no_rail_is_routed() {
        let r = Rules::asap7();
        for c in Cell::ALL {
            let s = Schematic::lal2(&r, c, Flavor::Lvt);
            let (sites, _) = sites(&s, &crate::place::place(&s, r.break_cols()));
            assert!(
                !sites.contains_key(VSS) && !sites.contains_key(VDD),
                "{}",
                s.name
            );
        }
    }

    /// Nets crossing a boundary: a net with accesses at boundaries 1 and 3,
    /// and one at gate column 1 and boundary 3, both cross boundary 2 (a
    /// net only at boundary 2 crosses none); the AND needs more than a
    /// 1-row cell's 6 tracks, and its 1-row routing fails on that bound.
    #[test]
    fn crossing_bounds_the_tracks() {
        let mut toy = Sites::new();
        let (lo, up) = (Band::Lower, Band::Upper);
        toy.insert(
            "a".into(),
            vec![Site::Sd(lo, Row::N, 1), Site::Sd(up, Row::N, 3)],
        );
        toy.insert(
            "b".into(),
            vec![Site::Gate(up, 1, Half::Whole), Site::Sd(lo, Row::P, 3)],
        );
        toy.insert("c".into(), vec![Site::Sd(lo, Row::N, 2)]);
        assert_eq!(crossing(&toy), 2);
        let r = Rules::asap7();
        let s = Schematic::lal2(&r, Cell::And, Flavor::Sram);
        let plan = crate::place::place(&s, r.break_cols());
        assert!(crossing(&sites(&s, &plan).0) > Template::new(&r, 1).tracks().len());
        let t = Template::new(&r, 1);
        let e = route(&t, &s, &plan, crate::draw::width(&t, &plan)).expect_err("1 row");
        assert!(e.contains("cross one column"), "{e}");
    }
}
