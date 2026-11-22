//! Negotiated routing, the fallback of [`crate::route`] when its
//! depth-first searches fail: each net in turn is rerouted alone against
//! the others' present routings, and may clash with them at a cost; the
//! cost of clashing with a net grows every round the two still clash, so
//! the net that needs a place most keeps it and the others move (rip-up
//! and reroute with history costs; the history is kept per pair of nets,
//! as in the breakout method of weighted constraints).
//!
//! A net's routing is a spine: one M2 track, which its accesses on that
//! track reach directly; its accesses on any other track share an M2
//! segment there, joined to the spine by an M3 bridge. No M1 strip
//! crosses a rail, so a placed cell's net with accesses on both sides of
//! the VDD rail needs a bridge, and a 4-row cell's upper tracks are
//! reached by bridges only. The rails, their M2 followpins and their ties
//! are fixed: nothing may clash with them. A net's own shapes keep the
//! spacing model as in the search ([`Board::fits`]). The search ends when
//! no two nets clash, or fails after [`ROUNDS`] rounds (a work budget).

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};

use crate::route::{Access, Bridge};
use crate::search::{Board, Lay, Models};
use crate::shapes::Rect;
use crate::template::{AccessShapes, Side, Site, Template};

/// The most rounds (every net rerouted once) before the search gives up.
pub const ROUNDS: usize = 200;

/// The search also gives up after this many rounds with no fewer clashes
/// than the fewest yet.
pub const STALL: usize = 60;

/// The cheapest ways an access tries, per spine. At 7 the placed AND and
/// OR need 4 rows (2 at 8); the Tier 2 placed-cell tests pin their sizes.
pub const BREADTH: usize = 8;

/// One net's routing.
#[derive(Debug, Clone)]
struct Pick {
    accesses: Vec<(Site, Side, AccessShapes)>,
    segments: Vec<Rect>,
    bridges: Vec<Bridge>,
}

impl Pick {
    fn shapes(&self) -> Vec<(Lay, Rect)> {
        let mut out = Vec::new();
        for (_, _, a) in &self.accesses {
            out.extend([(Lay::M1, a.m1), (Lay::V0, a.v0), (Lay::V1, a.v1)]);
            out.extend(a.lig.map(|g| (Lay::Lig, g)));
        }
        out.extend(self.segments.iter().map(|s| (Lay::M2, *s)));
        for b in &self.bridges {
            out.push((Lay::M3, b.m3));
            out.extend(b.v2.iter().map(|v| (Lay::V2, *v)));
        }
        out
    }
}

/// One way to make an access: its track, side, shapes, and its cost
/// against the other nets.
struct Opt {
    y: i64,
    side: Side,
    shapes: AccessShapes,
    cost: u64,
}

/// A negotiated routing of `nets` on top of `base` (the rails and their
/// ties, with net indices past the routed nets').
pub struct Negotiation<'a> {
    /// The template.
    pub t: &'a Template,
    /// The spacing models.
    pub models: &'a Models,
    /// The nets and their access sites (a net's index is its position).
    pub nets: &'a [(String, Vec<Site>)],
    /// The fixed shapes.
    pub base: &'a Board,
}

/// The routed accesses, each net's M2 segments, and the bridges.
pub type Routed = (
    Vec<Access>,
    BTreeMap<String, Vec<Rect>>,
    BTreeMap<String, Vec<Bridge>>,
);

impl Negotiation<'_> {
    /// Route every net, or say how many clashes were left. Adds its work
    /// to `tries`: each way an access tries, each bridge place tried and
    /// each shape priced against the other nets.
    pub fn route(&self, tries: &mut u64) -> Result<Routed, String> {
        let n = self.nets.len();
        let mut weight = vec![vec![1u64; n]; n];
        let mut picks: Vec<Option<Pick>> = vec![None; n];
        let (mut fewest, mut since) = (usize::MAX, 0);
        for round in 0..ROUNDS {
            for i in 0..n {
                let mut others = self.base.clone();
                for (j, p) in picks.iter().enumerate() {
                    for (l, s) in p.iter().filter(|_| j != i).flat_map(Pick::shapes) {
                        others.put(l, j, s);
                    }
                }
                let (_, p) = self
                    .best(i, &others, &weight[i], tries)
                    .ok_or_else(|| format!("{}: no routing clear of the rails", self.nets[i].0))?;
                picks[i] = Some(p);
            }
            let clashes = self.clashes(&picks);
            if clashes.is_empty() {
                return Ok(self.routed(picks));
            }
            if clashes.len() < fewest {
                (fewest, since) = (clashes.len(), round);
            } else if round - since >= STALL {
                return Err(format!(
                    "negotiated: {fewest} clashes at the fewest, none fewer in {STALL} rounds"
                ));
            }
            for (i, j) in clashes {
                weight[i][j] += 1;
                weight[j][i] += 1;
            }
        }
        Err(format!(
            "negotiated: {fewest} clashes at the fewest after {ROUNDS} rounds"
        ))
    }

    /// Every clashing pair of shapes of two nets, as the pair of nets.
    fn clashes(&self, picks: &[Option<Pick>]) -> Vec<(usize, usize)> {
        let mut board = Board::default();
        let mut out = Vec::new();
        for (i, p) in picks.iter().enumerate() {
            let shapes = p.as_ref().map(Pick::shapes).unwrap_or_default();
            for (l, s) in &shapes {
                out.extend(
                    board
                        .blockers(self.models, *l, i, s)
                        .into_iter()
                        .map(|j| (i, j)),
                );
            }
            for (l, s) in shapes {
                board.put(l, i, s);
            }
        }
        out
    }

    fn routed(&self, picks: Vec<Option<Pick>>) -> Routed {
        let (mut accesses, mut segments, mut bridges) =
            (Vec::new(), BTreeMap::new(), BTreeMap::new());
        for ((net, _), p) in self.nets.iter().zip(picks.into_iter().flatten()) {
            for (site, side, shapes) in p.accesses {
                accesses.push(Access {
                    net: net.clone(),
                    site,
                    side,
                    shapes,
                });
            }
            segments.insert(net.clone(), p.segments);
            if !p.bridges.is_empty() {
                bridges.insert(net.clone(), p.bridges);
            }
        }
        (accesses, segments, bridges)
    }

    /// Net `i`'s cheapest routing against `others`, where clashing with
    /// net `j` costs `weight[j]` per pair of shapes; none when every
    /// routing clashes with a rail. Adds the ways tried to `tries`.
    fn best(
        &self,
        i: usize,
        others: &Board,
        weight: &[u64],
        tries: &mut u64,
    ) -> Option<(u64, Pick)> {
        let t = self.t;
        let sites = &self.nets[i].1;
        let tracks = t.tracks();
        // each shape's cost, kept: the walk prices the same segments and
        // bridges again and again (each shape priced is work)
        let known: RefCell<HashMap<(Lay, Rect), Option<u64>>> = RefCell::default();
        let priced = Cell::new(0u64);
        let cost = |shapes: &[(Lay, Rect)]| -> Option<u64> {
            let mut c = 0;
            for key in shapes {
                let one = *known.borrow_mut().entry(*key).or_insert_with(|| {
                    priced.set(priced.get() + 1);
                    others
                        .blockers(self.models, key.0, i, &key.1)
                        .into_iter()
                        // a rail's index is past `weight`: no clash allowed
                        .map(|j| weight.get(j).copied())
                        .sum()
                });
                c += one?;
            }
            Some(c)
        };
        let mut opts: Vec<Vec<Opt>> = Vec::new();
        for &site in sites {
            let sides: &[Side] = match site {
                Site::Sd(..) => &[Side::Left],
                Site::Gate(..) => &[Side::Left, Side::Right],
            };
            let mut v = Vec::new();
            for &y in &tracks {
                for &side in sides {
                    let shapes = t.access(site, side, y);
                    let mut all = vec![
                        (Lay::M1, shapes.m1),
                        (Lay::V0, shapes.v0),
                        (Lay::V1, shapes.v1),
                    ];
                    all.extend(
                        shapes
                            .lig
                            .iter()
                            .flat_map(|g| [(Lay::Lig, *g), (Lay::Gcut, *g)]),
                    );
                    if let Some(cost) = cost(&all) {
                        v.push(Opt {
                            y,
                            side,
                            shapes,
                            cost,
                        });
                    }
                }
            }
            v.sort_by_key(|o| (o.cost, o.shapes.m1.h()));
            opts.push(v);
        }
        // spines: those most accesses reach directly first, then by the
        // shortest M1 there
        let mut spines: Vec<(usize, i64, i64)> = tracks
            .iter()
            .map(|&y| {
                let on: Vec<i64> = opts
                    .iter()
                    .filter_map(|v| v.iter().filter(|o| o.y == y).map(|o| o.shapes.m1.h()).min())
                    .collect();
                (sites.len() - on.len(), on.iter().sum(), y)
            })
            .collect();
        spines.sort();
        let mut walk = Walk {
            n: self,
            i,
            sites,
            ways: Vec::new(),
            spine: 0,
            own: Board::default(),
            chosen: Vec::new(),
            cost: &cost,
            best: None,
            tries: 0,
        };
        for (_, _, y) in spines {
            walk.spine = y;
            walk.ways = opts
                .iter()
                .map(|site_opts| {
                    let mut w: Vec<&Opt> = site_opts.iter().collect();
                    w.sort_by_key(|o| (o.cost, o.y != y, o.shapes.m1.h()));
                    w.truncate(BREADTH);
                    w
                })
                .collect();
            walk.access(0, 0);
            if walk.best.as_ref().is_some_and(|b| b.0 == 0) {
                break;
            }
        }
        *tries += walk.tries + priced.get();
        walk.best
    }
}

/// The cost of shapes against the other nets; none when one clashes
/// with a rail.
type Pricing<'a> = dyn Fn(&[(Lay, Rect)]) -> Option<u64> + 'a;

/// The branch-and-bound walk of one net's accesses on one spine.
struct Walk<'a, 'b> {
    n: &'a Negotiation<'b>,
    i: usize,
    sites: &'a [Site],
    ways: Vec<Vec<&'a Opt>>,
    spine: i64,
    own: Board,
    chosen: Vec<(Site, Side, AccessShapes)>,
    cost: &'a Pricing<'a>,
    best: Option<(u64, Pick)>,
    /// The ways and bridge places tried so far.
    tries: u64,
}

impl Walk<'_, '_> {
    fn bound(&self) -> u64 {
        self.best.as_ref().map_or(u64::MAX, |b| b.0)
    }

    /// Choose access `j` (of its [`BREADTH`] cheapest ways, those on the
    /// spine first among equals) and the rest, at cost `paid` so far.
    fn access(&mut self, j: usize, paid: u64) {
        if paid >= self.bound() {
            return;
        }
        if j == self.sites.len() {
            return self.finish(paid);
        }
        let (models, i) = (self.n.models, self.i);
        let len = self.ways[j].len();
        for idx in 0..len {
            let o = self.ways[j][idx];
            self.tries += 1;
            if paid + o.cost >= self.bound() || !self.own.fits_access(models, i, &o.shapes) {
                continue;
            }
            let m = self.own.mark();
            self.own.add_access(i, &o.shapes);
            self.chosen.push((self.sites[j], o.side, o.shapes.clone()));
            self.access(j + 1, paid + o.cost);
            self.chosen.pop();
            self.own.undo(&m);
        }
    }

    /// Add `shapes` of the net to its own board if they fit there and
    /// clear the rails; their cost against the other nets.
    fn place(&mut self, shapes: &[(Lay, Rect)]) -> Option<u64> {
        let c = (self.cost)(shapes)?;
        let m = self.own.mark();
        for (l, s) in shapes {
            if !self.own.fits(self.n.models, *l, self.i, s) {
                self.own.undo(&m);
                return None;
            }
            self.own.put(*l, self.i, *s);
        }
        Some(c)
    }

    /// The M2 segment of each track the chosen accesses use, each joined
    /// to the spine by the cheapest bridge, then the spine's segment; keep
    /// the routing when it is the cheapest yet.
    fn finish(&mut self, paid: u64) {
        let t = self.n.t;
        let r = &t.r;
        let spine = self.spine;
        let mut by_track: BTreeMap<i64, Vec<i64>> = BTreeMap::new();
        for (_, _, a) in &self.chosen {
            let (x, y) = ((a.v1.x0 + a.v1.x1) / 2, (a.v1.y0 + a.v1.y1) / 2);
            by_track.entry(y).or_default().push(x);
        }
        if by_track.len() == 1 && !by_track.contains_key(&spine) {
            // the same routing as with that track for spine
            return;
        }
        let m0 = self.own.mark();
        let mut spine_xs = by_track.get(&spine).cloned().unwrap_or_default();
        let (mut segments, mut bridges, mut total) = (Vec::new(), Vec::new(), paid);
        let ext = r.v2_w / 2 + r.v2_m3_end;
        for (&y, xs) in by_track.iter().filter(|(y, _)| **y != spine) {
            let (lo, hi) = (
                xs.iter().min().copied().unwrap_or(0),
                xs.iter().max().copied().unwrap_or(0),
            );
            let mid = (lo + hi) / 2;
            let mut cands: Vec<i64> = (0..)
                .map(|k| r.m3_track_offset + k * r.m3_track_pitch)
                .skip_while(|x| *x < lo - r.cpp)
                .take_while(|x| *x <= hi + r.cpp)
                .collect();
            cands.sort_by_key(|x| (x - mid).abs());
            let mut found: Option<(u64, i64, Rect, Bridge)> = None;
            for bx in cands {
                self.tries += 1;
                let seg = t.track_segment(y, &[lo.min(bx), hi.max(bx)]);
                let v2 = [Rect::square(bx, y, r.v2_w), Rect::square(bx, spine, r.v2_w)];
                let (y0, y1) = (y.min(spine), y.max(spine));
                let m3 = Rect::new(bx - r.m3_w / 2, y0 - ext, bx + r.m3_w / 2, y1 + ext);
                let shapes = [
                    (Lay::M2, seg),
                    (Lay::M3, m3),
                    (Lay::V2, v2[0]),
                    (Lay::V2, v2[1]),
                ];
                let m = self.own.mark();
                if let Some(c) = self.place(&shapes) {
                    self.own.undo(&m);
                    if found.as_ref().is_none_or(|f| c < f.0) {
                        found = Some((
                            c,
                            bx,
                            seg,
                            Bridge {
                                m3,
                                v2: v2.to_vec(),
                            },
                        ));
                        if c == 0 {
                            break;
                        }
                    }
                }
            }
            let Some((c, bx, seg, bridge)) = found.filter(|f| total + f.0 < self.bound()) else {
                self.own.undo(&m0);
                return;
            };
            let mut shapes = vec![(Lay::M2, seg), (Lay::M3, bridge.m3)];
            shapes.extend(bridge.v2.iter().map(|v| (Lay::V2, *v)));
            // the group's cheapest bridge fit on the same board a moment ago
            let again = self.place(&shapes);
            debug_assert_eq!(again, Some(c), "a bridge that fit no longer fits");
            total += c;
            spine_xs.push(bx);
            segments.push(seg);
            bridges.push(bridge);
        }
        let seg = t.track_segment(spine, &spine_xs);
        if let Some(c) = self.place(&[(Lay::M2, seg)]) {
            segments.push(seg);
            total += c;
            if total < self.bound() {
                let accesses = self.chosen.clone();
                self.best = Some((
                    total,
                    Pick {
                        accesses,
                        segments,
                        bridges,
                    },
                ));
            }
        }
        self.own.undo(&m0);
    }
}
