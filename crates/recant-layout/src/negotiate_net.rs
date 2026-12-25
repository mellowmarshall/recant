//! One net's routing in the negotiation ([`crate::negotiate`]), against
//! the other nets' present routings, in time polynomial in its accesses.
//!
//! A net's routing is a spine: one M2 track clear of the followpins,
//! which its accesses on that track reach directly. Its accesses on any
//! other track sit in clusters there: each cluster is one M2 segment over
//! its accesses, joined to the spine by its own M3 bridge. A track's
//! clusters are its accesses split in runs, the split of least cost
//! (an interval split over the accesses in x order), so two far accesses
//! on a lower track each take a short stub up to a spine in an upper row
//! and leave the track between them free, while near accesses share one
//! bridge and keep M3 sparse.
//!
//! Each spine is tried in turn, those most accesses reach directly first.
//! The accesses are chosen by a beam over the sites in x order: each way
//! of an access costs its own shapes and, off the spine, its cheapest
//! lone stub and bridge; the beam keeps [`BEAM`] sets of ways that fit
//! each other. The first spine with a routing that clashes with no other
//! net ends the search; else the cheapest routing found is kept.

use std::collections::{BTreeMap, HashMap};
use std::hash::{BuildHasherDefault, Hasher};

use crate::history_board::HistoryBoard;
use crate::negotiate_types::{Cluster, CostCache, Opt, State, add, plus};
use crate::route::Bridge;
use crate::search::{Board, Lay, Models};
use crate::shapes::Rect;
use crate::spatial_board::SpatialBoard;
use crate::template::{AccessShapes, Side, Site, Template};

/// The cheapest ways an access keeps, per spine.
pub const BREADTH: usize = 44;

/// The sets of ways the beam over a net's accesses keeps.
pub const BEAM: usize = 8;

/// A shape's cost against the other nets: its clashes with their present
/// routings (each at its pair's weight), then the history of clashes near
/// it. The history only breaks ties: a routing with no present clash
/// beats any with one.
pub type Cost = (u64, u64);

/// A routing's cost: its [`Cost`], then its bridges, then its M2 and M3
/// length (database units).
pub type Score = (u64, u64, usize, i64);

/// Fast deterministic non-cryptographic hasher for the shape-keyed maps.
#[derive(Default)]
pub struct FastHash(u64);

impl Hasher for FastHash {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0 ^ u64::from(b)).wrapping_mul(0x517cc1b727220a95);
        }
    }
    #[inline]
    fn write_u8(&mut self, i: u8) {
        self.0 = (self.0.rotate_left(5) ^ u64::from(i)).wrapping_mul(0x517cc1b727220a95);
    }
    #[inline]
    fn write_i64(&mut self, i: i64) {
        self.0 = (self.0.rotate_left(5) ^ i as u64).wrapping_mul(0x517cc1b727220a95);
    }
}

/// The weight of each pair of shapes (of two nets, on one layer) that
/// has clashed: the rounds it clashed in.
pub type Weights = HashMap<(Lay, Rect, Rect), u64, BuildHasherDefault<FastHash>>;

/// The key of the pair of shapes `a` and `b` on `l` in [`Weights`].
pub fn pair(l: Lay, a: Rect, b: Rect) -> (Lay, Rect, Rect) {
    let k = |r: &Rect| (r.x0, r.y0, r.x1, r.y1);
    if k(&a) <= k(&b) { (l, a, b) } else { (l, b, a) }
}

/// One net's routing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pick {
    /// The accesses.
    pub accesses: Vec<(Site, Side, AccessShapes)>,
    /// The M2 segments: the clusters', then the spine's.
    pub segments: Vec<Rect>,
    /// The clusters' bridges.
    pub bridges: Vec<Bridge>,
    /// A port's drop place ([`NetRoute::pin`]): kept clear, not drawn.
    pub pin: Vec<(Lay, Rect)>,
}

impl Pick {
    /// Every shape of the routing, its drop place's too.
    pub fn shapes(&self) -> Vec<(Lay, Rect)> {
        let mut out = Vec::new();
        self.for_each_shape(|l, r| out.push((l, r)));
        out
    }

    pub(crate) fn for_each_shape(&self, mut f: impl FnMut(Lay, Rect)) {
        for &(l, r) in &self.pin {
            f(l, r);
        }
        for (_, _, a) in &self.accesses {
            f(Lay::M1, a.m1);
            f(Lay::V0, a.v0);
            f(Lay::V1, a.v1);
            if let Some(g) = a.lig {
                f(Lay::Lig, g);
            }
        }
        for &s in &self.segments {
            f(Lay::M2, s);
        }
        for b in &self.bridges {
            f(Lay::M3, b.m3);
            for &v in &b.v2 {
                f(Lay::V2, v);
            }
        }
    }
}

/// Net `i` routed alone against `others`, where a shape clashing with
/// one of net `j` costs `weight[j]` and the pair's [`Weights`] (a rail's
/// index is past `weight`: no clash allowed).
pub struct NetRoute<'a> {
    /// The template.
    pub t: &'a Template,
    /// The spacing models.
    pub models: &'a Models,
    /// The net's index.
    pub i: usize,
    /// Its access sites.
    pub sites: &'a [Site],
    others: &'a SpatialBoard,
    /// Whether the net is a port: its spine keeps a drop place, a V2 and
    /// an M3 half an M4 pitch above and below it (to the nearest M4
    /// track), clear of the other nets, where a slice's pin drop
    /// ([`crate::grid_route`]) rises to an M4 track.
    pub pin: bool,
    /// The cost of clashing with each net.
    pub weight: &'a [u64],
    /// The weights of the pairs of shapes that have clashed.
    pub shapes: &'a Weights,
    history: &'a HistoryBoard,
    known: &'a mut CostCache,
    /// The work so far: each way and bridge place tried and each shape
    /// priced against the other nets.
    pub tries: u64,
}

impl<'a> NetRoute<'a> {
    /// The routing of net `i` of `sites` (with a drop place when `pin`)
    /// against `others` at `weight` and the `history` of clashes.
    pub(crate) fn new(
        t: &'a Template,
        models: &'a Models,
        (i, pin): (usize, bool),
        sites: &'a [Site],
        (others, history): (&'a SpatialBoard, &'a HistoryBoard),
        (weight, shapes): (&'a [u64], &'a Weights),
        known: &'a mut CostCache,
    ) -> NetRoute<'a> {
        known.clear();
        NetRoute {
            t,
            models,
            i,
            sites,
            pin,
            others,
            weight,
            shapes,
            history,
            known,
            tries: 0,
        }
    }

    /// The cost of `shapes` against the other nets; none when one clashes
    /// with a rail.
    pub(crate) fn price(&mut self, shapes: &[(Lay, Rect)]) -> Option<Cost> {
        let mut c = (0, 0);
        for key in shapes {
            let one = match self.known.get(key) {
                Some(v) => *v,
                None => {
                    self.tries += 1;
                    let present = self.others.price_against(
                        self.models,
                        key.0,
                        self.i,
                        &key.1,
                        self.weight,
                        self.shapes,
                    );
                    let v = present.map(|p| {
                        let past = self.history.clash_cost(self.models, key.0, self.i, &key.1);
                        (p, past)
                    });
                    self.known.insert(*key, v);
                    v
                }
            };
            c = plus(c, one?);
        }
        Some(c)
    }

    /// The cheapest routing; none when every routing clashes with a rail.
    pub fn route(&mut self) -> Option<(Score, Pick)> {
        let t = self.t;
        let tracks: Vec<i64> = (t.tracks().into_iter())
            .filter(|&y| self.price(&[(Lay::M2, t.track_segment(y, &[0]))]).is_some())
            .collect();
        let mut opts: Vec<Vec<Opt>> = Vec::new();
        for &site in self.sites {
            let sides: &[Side] = match site {
                Site::Sd(..) => &[Side::Left],
                Site::Gate(..) => &[Side::Left, Side::Right],
            };
            let mut v = Vec::new();
            for &y in &tracks {
                for &side in sides {
                    let shapes = t.access(site, side, y);
                    let mut all = [
                        (Lay::M1, shapes.m1),
                        (Lay::V0, shapes.v0),
                        (Lay::V1, shapes.v1),
                        (Lay::Lig, shapes.m1),
                        (Lay::Gcut, shapes.m1),
                    ];
                    let len = if let Some(g) = shapes.lig {
                        all[3] = (Lay::Lig, g);
                        all[4] = (Lay::Gcut, g);
                        5
                    } else {
                        3
                    };
                    if let Some(cost) = self.price(&all[..len]) {
                        v.push(Opt {
                            y,
                            side,
                            shapes,
                            cost,
                        });
                    }
                }
            }
            opts.push(v);
        }
        let mut spines: Vec<(usize, i64, i64)> = tracks
            .iter()
            .map(|&y| {
                let mut count = 0usize;
                let mut sum = 0i64;
                for v in &opts {
                    let min_h = v.iter().filter(|o| o.y == y).map(|o| o.shapes.m1.h()).min();
                    if let Some(h) = min_h {
                        count += 1;
                        sum += h;
                    }
                }
                (self.sites.len() - count, sum, y)
            })
            .collect();
        spines.sort();
        let mut order: Vec<usize> = (0..self.sites.len()).collect();
        order.sort_by_key(|&j| t.access_x(self.sites[j], Side::Left));
        let mut best: Option<(Score, Pick)> = None;
        for (_, _, spine) in spines {
            for (_, _, chosen, _) in self.beam(&opts, &order, spine) {
                let Some(p) = self.assemble(spine, &chosen) else {
                    continue;
                };
                if best.as_ref().is_none_or(|b| p.0 < b.0) {
                    best = Some(p);
                }
            }
            if best.as_ref().is_some_and(|b| b.0.0 == 0) {
                break;
            }
        }
        best
    }

    /// The cheapest lone stub and bridge from an access at `x` on track
    /// `y` to `spine`, at the 4 M3 tracks nearest `x` (as a cluster's
    /// search, [`Self::cluster`]).
    fn stub(&mut self, x: i64, y: i64, spine: i64) -> Option<Cost> {
        let r = &self.t.r;
        let k = (x - r.m3_track_offset).div_euclid(r.m3_track_pitch).max(0);
        let mut best = None;
        for k in [k.saturating_sub(1), k, k + 1, k + 2] {
            let bx = r.m3_track_offset + k * r.m3_track_pitch;
            self.tries += 1;
            if let Some(c) = self.stub_cost(x, y, spine, bx) {
                best = Some(best.map_or(c, |b: Cost| b.min(c)));
            }
        }
        best
    }

    pub(crate) fn stub_cost(&mut self, x: i64, y: i64, spine: i64, bx: i64) -> Option<Cost> {
        let (seg, m3, v2) = Cluster::geom(self.t, x, x, y, spine, bx);
        self.price(&Cluster::raw_shapes(seg, m3, v2))
    }

    /// The cluster over accesses at `xs` on track `y`, bridged to `spine`
    /// at `bx`, priced; none when it clashes with a rail.
    pub(crate) fn cluster_at(
        &mut self,
        xs: &[i64],
        y: i64,
        spine: i64,
        bx: i64,
    ) -> Option<Cluster> {
        let (seg, m3, v2) = Cluster::geom(self.t, xs[0], xs[xs.len() - 1], y, spine, bx);
        let clash = self.price(&Cluster::raw_shapes(seg, m3, v2))?;
        Some(Cluster { seg, m3, v2, clash })
    }

    /// The beam over the sites in x order on `spine`: the [`BEAM`]
    /// cheapest sets of ways that fit each other, cheapest first.
    fn beam<'o>(&mut self, opts: &'o [Vec<Opt>], order: &[usize], spine: i64) -> Vec<State<'o>> {
        let mut ways: Vec<Vec<(Cost, &Opt)>> = Vec::new();
        for site_opts in opts {
            let mut w = Vec::new();
            for o in site_opts {
                let extra = match o.y == spine {
                    true => Some((0, 0)),
                    false => self.stub(o.x(), o.y, spine),
                };
                if let Some(e) = extra {
                    w.push((plus(o.cost, e), o));
                }
            }
            w.sort_by_key(|(c, o)| (*c, o.y != spine, o.shapes.m1.h()));
            w.truncate(BREADTH);
            ways.push(w);
        }
        let mut states: Vec<State<'o>> = vec![((0, 0), 0, Vec::new(), Board::default())];
        for &j in order {
            let mut next = Vec::new();
            for (parent, (paid, off, _, own)) in states.iter().enumerate() {
                for &(c, o) in &ways[j] {
                    self.tries += 1;
                    if own.fits_access(self.models, self.i, &o.shapes) {
                        next.push((plus(*paid, c), off + usize::from(o.y != spine), parent, o));
                    }
                }
            }
            next.sort_by_key(|&(cost, off, _, _)| (cost, off));
            states = next
                .into_iter()
                .take(BEAM)
                .map(|(cost, off, parent, o)| {
                    let (_, _, chosen, own) = &states[parent];
                    let mut own = own.clone();
                    own.add_access(self.i, &o.shapes);
                    let mut chosen = chosen.clone();
                    chosen.push((j, o));
                    (cost, off, chosen, own)
                })
                .collect();
        }
        states
    }

    /// The routing of the ways `chosen` on `spine`: each other track's
    /// accesses split in clusters at least cost, then the spine's
    /// segment; none when its own shapes do not fit or one clashes with
    /// a rail.
    fn assemble(&mut self, spine: i64, chosen: &[(usize, &Opt)]) -> Option<(Score, Pick)> {
        let mut own = Board::default();
        let mut score: Score = (0, 0, 0, 0);
        let mut accesses = Vec::new();
        let mut spine_xs = Vec::new();
        let mut tracks: BTreeMap<i64, Vec<i64>> = BTreeMap::new();
        for (j, o) in chosen {
            own.add_access(self.i, &o.shapes);
            (score.0, score.1) = plus((score.0, score.1), o.cost);
            accesses.push((self.sites[*j], o.side, o.shapes.clone()));
            match o.y == spine {
                true => spine_xs.push(o.x()),
                false => tracks.entry(o.y).or_default().push(o.x()),
            }
        }
        let (mut segments, mut bridges) = (Vec::new(), Vec::new());
        for (y, mut xs) in tracks {
            xs.sort_unstable();
            for c in self.split(&mut own, &xs, y, spine)? {
                score = add(score, c.score());
                for (l, s) in c.shapes() {
                    own.put(l, self.i, s);
                }
                spine_xs.push((c.m3.x0 + c.m3.x1) / 2);
                segments.push(c.seg);
                bridges.push(c.bridge());
            }
        }
        let mut pin = Vec::new();
        if self.pin {
            let (x, shapes, cost) = self.drop_place(&own, spine, &spine_xs)?;
            (score.0, score.1) = plus((score.0, score.1), cost);
            spine_xs.push(x);
            pin = shapes.to_vec();
        }
        let seg = self.t.track_segment(spine, &spine_xs);
        if !own.fits(self.models, Lay::M2, self.i, &seg) {
            return None;
        }
        (score.0, score.1) = plus((score.0, score.1), self.price(&[(Lay::M2, seg)])?);
        score.3 += seg.w();
        segments.push(seg);
        let pick = Pick {
            accesses,
            segments,
            bridges,
            pin,
        };
        Some((score, pick))
    }
}
