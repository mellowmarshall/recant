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

use crate::place::{Plan, Row};
use crate::schematic::{Schematic, VDD, VSS};
use crate::shapes::{Rect, Spacing};
use crate::template::{AccessShapes, Half, Side, Site, Template};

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
    pub bridges: BTreeMap<String, Bridge>,
    /// Source/drain regions tied to a rail: (row, boundary).
    pub rail_ties: Vec<(Row, usize)>,
}

/// Whether a stripe is cut: its NMOS and PMOS gates differ.
pub fn cut(plan: &Plan, c: usize) -> bool {
    matches!((&plan.n[c], &plan.p[c]), (Some(a), Some(b)) if a.gate != b.gate)
}

/// The access sites of each net.
pub type Sites = BTreeMap<String, Vec<Site>>;

/// The access sites of every net (rail nets excluded), and the rail ties.
pub fn sites(s: &Schematic, plan: &Plan) -> (Sites, Vec<(Row, usize)>) {
    let mut out: BTreeMap<String, Vec<Site>> = BTreeMap::new();
    let mut ties = Vec::new();
    let gate_nets: Vec<&str> = s.fets.iter().map(|f| f.g.as_str()).collect();
    for row in [Row::N, Row::P] {
        for k in 0..=plan.cols() {
            let Some(net) = plan.sd(row, k) else { continue };
            let rail = match row {
                Row::N => VSS,
                Row::P => VDD,
            };
            if net == rail {
                ties.push((row, k));
                continue;
            }
            let regions = plan.regions(Row::N, net) + plan.regions(Row::P, net);
            if s.is_port(net) || regions > 1 || gate_nets.contains(&net) {
                out.entry(net.to_string())
                    .or_default()
                    .push(Site::Sd(row, k));
            }
        }
    }
    for c in 0..plan.cols() {
        let (n, p) = (&plan.n[c], &plan.p[c]);
        if cut(plan, c) {
            for (d, half) in [(n, Half::N), (p, Half::P)] {
                let g = &d.as_ref().expect("cut stripe has both").gate;
                out.entry(g.clone()).or_default().push(Site::Gate(c, half));
            }
        } else if let Some(d) = n.as_ref().or(p.as_ref()) {
            out.entry(d.gate.clone())
                .or_default()
                .push(Site::Gate(c, Half::Whole));
        }
    }
    (out, ties)
}

/// Shapes placed so far, by layer, each with its net.
#[derive(Debug, Clone, Default)]
struct Board {
    m1: Vec<(String, Rect)>,
    v0: Vec<(String, Rect)>,
    v1: Vec<(String, Rect)>,
    lig: Vec<(String, Rect)>,
    m2: Vec<(String, Rect)>,
    v2: Vec<(String, Rect)>,
    m3: Vec<(String, Rect)>,
}

/// The spacing models of the routed layers.
struct Models {
    m1: Spacing,
    v0: Spacing,
    v1: Spacing,
    lig: Spacing,
    m2: Spacing,
    v2: Spacing,
    m3: Spacing,
}

fn fits(list: &[(String, Rect)], net: &str, r: &Rect, sp: &Spacing, via: bool) -> bool {
    list.iter().all(|(n, o)| {
        if o.touches(r) {
            // a via touching another via is never wanted; metal and LIG
            // may touch their own net only
            !via && n == net
        } else {
            !sp.clash(o, r)
        }
    })
}

impl Board {
    fn fits(&self, m: &Models, net: &str, a: &AccessShapes) -> bool {
        fits(&self.m1, net, &a.m1, &m.m1, false)
            && fits(&self.v0, net, &a.v0, &m.v0, true)
            && fits(&self.v1, net, &a.v1, &m.v1, true)
            && a.lig
                .is_none_or(|l| fits(&self.lig, net, &l, &m.lig, false))
    }

    fn add(&mut self, net: &str, a: &AccessShapes) {
        self.m1.push((net.to_string(), a.m1));
        self.v0.push((net.to_string(), a.v0));
        self.v1.push((net.to_string(), a.v1));
        if let Some(l) = a.lig {
            self.lig.push((net.to_string(), l));
        }
    }
}

/// Route `s` placed as `plan`, cell width `w` (database units).
pub fn route(t: &Template, s: &Schematic, plan: &Plan, w: i64) -> Result<Routing, String> {
    let r = &t.r;
    let models = Models {
        m1: Spacing::m1(r),
        v0: Spacing::via(r.v0_space, r.v0_corner),
        v1: Spacing::via(r.v1_space, r.v1_corner),
        lig: Spacing::lig(r),
        m2: Spacing::m2(r),
        v2: Spacing::via(r.v2_space, r.v2_corner),
        m3: Spacing::m3(r),
    };
    let (sites, ties) = sites(s, plan);
    let mut board = Board::default();
    board.m1.push((VSS.to_string(), t.rail(0, w)));
    board.m1.push((VDD.to_string(), t.rail(t.height(), w)));
    for &(row, k) in &ties {
        let y = if row == Row::N { 0 } else { t.height() };
        let net = if row == Row::N { VSS } else { VDD };
        board
            .v0
            .push((net.to_string(), Rect::square(t.x_sd(k), y, r.v0_w)));
    }
    let mut nets: Vec<(&String, &Vec<Site>)> = sites.iter().collect();
    nets.sort_by_key(|(n, v)| (std::cmp::Reverse(v.len()), n.to_string()));
    let mut search = Search {
        t,
        models: &models,
        nets: &nets,
        tracks: t.tracks(),
        steps: 0,
        accesses: Vec::new(),
        segments: BTreeMap::new(),
        bridges: BTreeMap::new(),
    };
    if !search.net(0, &mut board) {
        return Err(format!(
            "{}: no routing on {} tracks after {} steps",
            s.name,
            search.tracks.len(),
            search.steps
        ));
    }
    Ok(Routing {
        accesses: search.accesses,
        segments: search.segments,
        bridges: search.bridges,
        rail_ties: ties,
    })
}

/// The search's bound on placement attempts: past it the cell is reported
/// unroutable rather than searched longer.
const MAX_STEPS: usize = 1_000_000;

/// How many of the nearest tracks an access tries (8 routes the OR and
/// the latch pair in 3 rows; 5 did not).
const TRACK_CHOICES: usize = 8;

struct Search<'a> {
    t: &'a Template,
    models: &'a Models,
    nets: &'a [(&'a String, &'a Vec<Site>)],
    tracks: Vec<i64>,
    steps: usize,
    accesses: Vec<Access>,
    segments: BTreeMap<String, Vec<Rect>>,
    bridges: BTreeMap<String, Bridge>,
}

impl Search<'_> {
    /// Route nets `i..`.
    fn net(&mut self, i: usize, board: &mut Board) -> bool {
        let Some(&(net, sites)) = self.nets.get(i) else {
            return true;
        };
        self.access(i, net, sites, 0, board)
    }

    /// The tracks an access at `site` tries, nearest its own height first.
    fn choices(&self, site: Site) -> Vec<i64> {
        let natural = match site {
            Site::Sd(row, _) => self.t.band_centre(row),
            Site::Gate(_, h) => {
                let (lo, hi) = self.t.lig_range(h);
                (lo + hi) / 2
            }
        };
        let mut order = self.tracks.clone();
        order.sort_by_key(|y| (y - natural).abs());
        order.truncate(TRACK_CHOICES);
        order
    }

    /// Place access `j..` of net `i`, then its M2 segments and bridge,
    /// then the next nets.
    fn access(&mut self, i: usize, net: &str, sites: &[Site], j: usize, board: &mut Board) -> bool {
        self.steps += 1;
        if self.steps > MAX_STEPS {
            return false;
        }
        if j == sites.len() {
            return self.finish(i, net, sites.len(), board);
        }
        let site = sites[j];
        let sides: &[Side] = match site {
            Site::Sd(..) => &[Side::Left],
            Site::Gate(..) => &[Side::Left, Side::Right],
        };
        for y in self.choices(site) {
            for &side in sides {
                let shapes = self.t.access(site, side, y);
                if !board.fits(self.models, net, &shapes) {
                    continue;
                }
                let saved = board.clone();
                board.add(net, &shapes);
                self.accesses.push(Access {
                    net: net.to_string(),
                    site,
                    side,
                    shapes,
                });
                if self.access(i, net, sites, j + 1, board) {
                    return true;
                }
                self.accesses.pop();
                *board = saved;
            }
        }
        false
    }

    /// The M2 segments of the last `n` accesses (net `net`), joined by an
    /// M3 bridge when they use more than one track; then the next nets.
    fn finish(&mut self, i: usize, net: &str, n: usize, board: &mut Board) -> bool {
        let r = &self.t.r;
        let start = self.accesses.len() - n;
        let mut by_track: BTreeMap<i64, Vec<i64>> = BTreeMap::new();
        for a in &self.accesses[start..] {
            let x = (a.shapes.v1.x0 + a.shapes.v1.x1) / 2;
            by_track
                .entry((a.shapes.v1.y0 + a.shapes.v1.y1) / 2)
                .or_default()
                .push(x);
        }
        let mut bridge_xs: Vec<Option<i64>> = vec![None];
        if by_track.len() > 1 {
            let xs: Vec<i64> = by_track.values().flatten().copied().collect();
            let (lo, hi) = (
                *xs.iter().min().unwrap_or(&0),
                *xs.iter().max().unwrap_or(&0),
            );
            let mid = (lo + hi) / 2;
            let mut cands: Vec<i64> = (0..)
                .map(|k| r.m3_track_offset + k * r.m3_track_pitch)
                .skip_while(|x| *x < lo - r.cpp)
                .take_while(|x| *x <= hi + r.cpp)
                .collect();
            cands.sort_by_key(|x| (x - mid).abs());
            bridge_xs = cands.into_iter().map(Some).collect();
        }
        for bx in bridge_xs {
            let saved = board.clone();
            let mut segs = Vec::new();
            let mut v2s = Vec::new();
            let mut ok = true;
            for (&y, xs) in &by_track {
                let mut xs = xs.clone();
                if let Some(bx) = bx {
                    xs.push(bx);
                    v2s.push(Rect::square(bx, y, r.v2_w));
                }
                let seg = self.t.track_segment(y, &xs);
                if !fits(&board.m2, net, &seg, &self.models.m2, false) {
                    ok = false;
                    break;
                }
                board.m2.push((net.to_string(), seg));
                segs.push(seg);
            }
            let m3 = bx.map(|bx| {
                let (y0, y1) = (by_track.keys().min(), by_track.keys().max());
                let (y0, y1) = (*y0.unwrap_or(&0), *y1.unwrap_or(&0));
                let ext = r.v2_w / 2 + r.v2_m3_end;
                Rect::new(bx - r.m3_w / 2, y0 - ext, bx + r.m3_w / 2, y1 + ext)
            });
            if let (true, Some(m3)) = (ok, m3) {
                ok = fits(&board.m3, net, &m3, &self.models.m3, false)
                    && v2s
                        .iter()
                        .all(|v| fits(&board.v2, net, v, &self.models.v2, true));
            }
            if ok {
                if let Some(m3) = m3 {
                    board.m3.push((net.to_string(), m3));
                    board.v2.extend(v2s.iter().map(|v| (net.to_string(), *v)));
                    self.bridges.insert(
                        net.to_string(),
                        Bridge {
                            m3,
                            v2: v2s.clone(),
                        },
                    );
                }
                self.segments.insert(net.to_string(), segs);
                if self.net(i + 1, board) {
                    return true;
                }
                self.segments.remove(net);
                self.bridges.remove(net);
            }
            *board = saved;
        }
        false
    }
}
