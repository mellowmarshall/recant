//! The routing search ([`crate::route`]): a depth-first search over every
//! access of a net (its M2 track and, for a gate, its side), then the net's
//! M2 segments and M3 bridge, then the next net; a net that does not fit
//! backtracks into the earlier ones. It rejects any shape too close to
//! another (the conservative spacing model of [`crate::shapes`]) or
//! touching another net's shape on the same layer.
//!
//! The board keeps every placed shape with its net's index; a step undoes
//! its shapes by truncating the board to a mark, so no step copies it.
//! An access tries the tracks its net already uses first, and drops a
//! track where its net's M2 would touch another net's at once, not after
//! the net's last access.

use std::collections::BTreeMap;

use crate::route::{Access, Bridge};
use crate::shapes::{Rect, Spacing};
use crate::template::{AccessShapes, Side, Site, Template};

/// The routed layers, in board order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Lay {
    /// Metal 1.
    M1 = 0,
    /// V0.
    V0,
    /// V1.
    V1,
    /// LIG.
    Lig,
    /// Metal 2.
    M2,
    /// V2.
    V2,
    /// Metal 3.
    M3,
    /// The middle gate cuts (fixed): a LIG above or below one keeps its
    /// vertical spacing from it.
    Gcut,
}

pub(crate) const LAYS: usize = 8;

/// Shapes placed so far, per layer, each with its net's index.
#[derive(Debug, Clone, Default)]
pub struct Board {
    on: [Vec<(usize, Rect)>; LAYS],
}

/// A board's size, to undo back to.
pub type Mark = [usize; LAYS];

impl Board {
    /// Place `r` of net `net` on `l`.
    pub fn put(&mut self, l: Lay, net: usize, r: Rect) {
        self.on[l as usize].push((net, r));
    }

    /// Its size now, to [`Board::undo`] back to.
    pub fn mark(&self) -> Mark {
        std::array::from_fn(|k| self.on[k].len())
    }

    /// Drop every shape placed after `m`.
    pub fn undo(&mut self, m: &Mark) {
        for (v, n) in self.on.iter_mut().zip(m) {
            v.truncate(*n);
        }
    }

    /// Whether `r` of net `net` fits on `l`: no shape blocks it.
    pub fn fits(&self, sp: &Models, l: Lay, net: usize, r: &Rect) -> bool {
        self.on[l as usize]
            .iter()
            .all(|(n, o)| !blocks(sp, l, net, r, *n, o))
    }

    pub(crate) fn layers(&self) -> &[Vec<(usize, Rect)>; LAYS] {
        &self.on
    }

    /// Every shape on `l` that blocks `r` of net `net`, with its net.
    pub fn blockers(&self, sp: &Models, l: Lay, net: usize, r: &Rect) -> Vec<(usize, Rect)> {
        self.on[l as usize]
            .iter()
            .filter(|(n, o)| blocks(sp, l, net, r, *n, o))
            .copied()
            .collect()
    }

    /// Total weighted clash cost of `r` of net `net` on `l` (`None` if any
    /// blocking shape belongs to a rail whose index is past `weight`).
    pub fn clash_cost(
        &self,
        sp: &Models,
        l: Lay,
        net: usize,
        r: &Rect,
        weight: &[u64],
    ) -> Option<u64> {
        let mut total = 0u64;
        for (n, o) in &self.on[l as usize] {
            if blocks(sp, l, net, r, *n, o) {
                total += *weight.get(*n)?;
            }
        }
        Some(total)
    }

    /// Whether `r` on `l` touches a shape of another net than `net`.
    fn hits(&self, l: Lay, net: usize, r: &Rect) -> bool {
        self.on[l as usize]
            .iter()
            .any(|(n, o)| *n != net && o.touches(r))
    }

    /// Whether every shape of access `a` of net `net` fits.
    pub fn fits_access(&self, sp: &Models, net: usize, a: &AccessShapes) -> bool {
        self.fits(sp, Lay::M1, net, &a.m1)
            && self.fits(sp, Lay::V0, net, &a.v0)
            && self.fits(sp, Lay::V1, net, &a.v1)
            && a.lig.is_none_or(|g| {
                self.fits(sp, Lay::Lig, net, &g) && self.fits(sp, Lay::Gcut, net, &g)
            })
    }

    /// Place every shape of access `a` of net `net`.
    pub fn add_access(&mut self, net: usize, a: &AccessShapes) {
        self.put(Lay::M1, net, a.m1);
        self.put(Lay::V0, net, a.v0);
        self.put(Lay::V1, net, a.v1);
        if let Some(g) = a.lig {
            self.put(Lay::Lig, net, g);
        }
    }
}

/// Whether shape `o` of net `n` blocks `r` of net `net` on `l`: too close,
/// or touching where touching is not wanted (a via touching another via is
/// never wanted; metal and LIG may touch their own net only).
pub(crate) fn blocks(sp: &Models, l: Lay, net: usize, r: &Rect, n: usize, o: &Rect) -> bool {
    if l == Lay::Gcut {
        // LIG.GCUT.S.11 is vertical: a gap under the spacing where the two
        // overlap in x, or meet at a corner (side by side is no gap)
        let space = sp.0[l as usize].space;
        let x_over = o.x1.min(r.x1) - o.x0.max(r.x0);
        let gap = (o.y0 - r.y1).max(r.y0 - o.y1);
        return (x_over > 0 && gap < space) || (x_over == 0 && (0..space).contains(&gap));
    }
    if o.touches(r) {
        matches!(l, Lay::V0 | Lay::V1 | Lay::V2) || n != net
    } else {
        sp.0[l as usize].clash(o, r)
    }
}

/// The spacing model of each routed layer, in board order.
pub struct Models([Spacing; LAYS]);

impl Models {
    /// The models of the template's rules.
    pub fn new(t: &Template) -> Models {
        let r = &t.r;
        Models([
            Spacing::m1(r),
            Spacing::via(r.v0_space, r.v0_corner),
            Spacing::via(r.v1_space, r.v1_corner),
            Spacing::lig(r),
            Spacing::m2(r),
            Spacing::via(r.v2_space, r.v2_corner),
            Spacing::m3(r),
            Spacing::via(r.lig_gcut_space, r.lig_gcut_space),
        ])
    }

    pub(crate) fn spacing(&self, l: Lay) -> &Spacing {
        &self.0[l as usize]
    }
}

struct PendingAccess {
    net: usize,
    site: Site,
    side: Side,
    shapes: AccessShapes,
}

impl PendingAccess {
    fn track(&self) -> i64 {
        (self.shapes.v1.y0 + self.shapes.v1.y1) / 2
    }

    fn x(&self) -> i64 {
        (self.shapes.v1.x0 + self.shapes.v1.x1) / 2
    }
}

struct TrackOrder {
    buf: [i64; 32],
    len: usize,
    overflow: Vec<i64>,
}

impl TrackOrder {
    fn as_slice(&self) -> &[i64] {
        if self.overflow.is_empty() {
            &self.buf[..self.len]
        } else {
            &self.overflow
        }
    }
}

fn natural_y(t: &Template, site: Site) -> i64 {
    t.lift(site.band())
        + match site {
            Site::Sd(_, row, _) => t.band_centre(row),
            Site::Gate(_, _, h) => {
                let (lo, hi) = t.lig_range(h);
                (lo + hi) / 2
            }
        }
}

fn fill_order(base: &[i64], used: &[PendingAccess], mut push: impl FnMut(i64)) {
    if used.is_empty() {
        for &y in base {
            push(y);
        }
    } else {
        for want in [true, false] {
            for &y in base {
                if used.iter().any(|a| a.track() == y) == want {
                    push(y);
                }
            }
        }
    }
}

/// How a search runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mode {
    /// How many of the nearest tracks an access tries.
    pub tracks: usize,
    /// The bound on placement attempts: past it the search gives up.
    pub steps: usize,
}

/// One search over `nets` (each with its access sites; a net's index in
/// the board is its position here).
pub struct Search<'a> {
    /// The template.
    pub t: &'a Template,
    /// The spacing models.
    pub models: &'a Models,
    /// The nets and their access sites.
    pub nets: &'a [(String, Vec<Site>)],
    /// The cell's M2 tracks.
    pub tracks: Vec<i64>,
    /// How it runs.
    pub mode: Mode,
    /// Placement attempts so far.
    pub steps: usize,
    /// The most nets routed at once (how far a failed search got).
    pub deepest: usize,
    /// The accesses placed.
    pub accesses: Vec<Access>,
    /// Each routed net's M2 segments.
    pub segments: BTreeMap<String, Vec<Rect>>,
    /// Each routed net's bridge.
    pub bridges: BTreeMap<String, Vec<Bridge>>,
    site_tracks: Vec<Vec<Vec<i64>>>,
    pending: Vec<PendingAccess>,
}

impl<'a> Search<'a> {
    pub(crate) fn new(
        t: &'a Template,
        models: &'a Models,
        nets: &'a [(String, Vec<Site>)],
        tracks: Vec<i64>,
        mode: Mode,
    ) -> Search<'a> {
        let site_tracks = nets
            .iter()
            .map(|(_, sites)| {
                sites
                    .iter()
                    .map(|&site| {
                        let natural = natural_y(t, site);
                        let mut order = tracks.clone();
                        order.sort_by_key(|y| (y - natural).abs());
                        order.truncate(mode.tracks);
                        order
                    })
                    .collect()
            })
            .collect();
        Search {
            t,
            models,
            nets,
            tracks,
            mode,
            steps: 0,
            deepest: 0,
            accesses: Vec::new(),
            segments: BTreeMap::new(),
            bridges: BTreeMap::new(),
            site_tracks,
            pending: Vec::new(),
        }
    }

    /// Route net `i` and the nets after it on `board`.
    pub fn net(&mut self, i: usize, board: &mut Board) -> bool {
        self.deepest = self.deepest.max(i);
        let Some((_, sites)) = self.nets.get(i) else {
            let nets = self.nets;
            self.accesses = self
                .pending
                .drain(..)
                .map(|a| Access {
                    net: nets[a.net].0.clone(),
                    site: a.site,
                    side: a.side,
                    shapes: a.shapes,
                })
                .collect();
            return true;
        };
        let start = self.pending.len();
        self.access(i, sites, start, board)
    }

    /// The tracks an access at `site` tries: of the nearest
    /// [`Mode::tracks`] to its own height, the tracks its net's accesses
    /// `start..` already use first (fewer segments), then nearest first.
    fn choices(&self, i: usize, j: usize, start: usize) -> TrackOrder {
        let base = &self.site_tracks[i][j];
        let used = &self.pending[start..];
        if base.len() <= 32 {
            let mut buf = [0i64; 32];
            let mut len = 0;
            fill_order(base, used, |y| {
                buf[len] = y;
                len += 1;
            });
            TrackOrder {
                buf,
                len,
                overflow: Vec::new(),
            }
        } else {
            let mut overflow = Vec::with_capacity(base.len());
            fill_order(base, used, |y| overflow.push(y));
            TrackOrder {
                buf: [0i64; 32],
                len: 0,
                overflow,
            }
        }
    }

    /// Whether net `i`'s M2 segment on track `y` over its accesses
    /// `start..` and one more at `x` touches no other net's M2. The final
    /// segment covers it, so a touch here fails [`Search::finish`]; the
    /// search drops the track at once. (Only touching: the spacing of a
    /// short piece is not that of the longer final segment.)
    fn segment_fits(&self, board: &Board, i: usize, start: usize, y: i64, x: i64) -> bool {
        let (lo, hi) = self.pending[start..]
            .iter()
            .filter(|a| a.track() == y)
            .fold((x, x), |(lo, hi), a| (lo.min(a.x()), hi.max(a.x())));
        !board.hits(Lay::M2, i, &self.t.track_segment(y, &[lo, hi]))
    }

    /// Place access `accesses.len() - start` of net `i`, then the rest,
    /// its M2 segments and bridge, then the next nets.
    fn access(&mut self, i: usize, sites: &[Site], start: usize, board: &mut Board) -> bool {
        self.steps += 1;
        if self.steps > self.mode.steps {
            return false;
        }
        let j = self.pending.len() - start;
        if j == sites.len() {
            return self.finish(i, start, board);
        }
        let site = sites[j];
        let sides: &[Side] = match site {
            Site::Sd(..) => &[Side::Left],
            Site::Gate(..) => &[Side::Left, Side::Right],
        };
        let order = self.choices(i, j, start);
        for &y in order.as_slice() {
            for &side in sides {
                let shapes = self.t.access(site, side, y);
                let x = (shapes.v1.x0 + shapes.v1.x1) / 2;
                if !board.fits_access(self.models, i, &shapes)
                    || !self.segment_fits(board, i, start, y, x)
                {
                    continue;
                }
                let m = board.mark();
                board.add_access(i, &shapes);
                self.pending.push(PendingAccess {
                    net: i,
                    site,
                    side,
                    shapes,
                });
                if self.access(i, sites, start, board) {
                    return true;
                }
                self.pending.pop();
                board.undo(&m);
                if self.steps > self.mode.steps {
                    return false;
                }
            }
        }
        false
    }

    /// The M2 segments of net `i`'s accesses `start..`, joined by an M3
    /// bridge when they use more than one track; then the next nets.
    fn finish(&mut self, i: usize, start: usize, board: &mut Board) -> bool {
        let r = &self.t.r;
        let nets = self.nets;
        let net = &nets[i].0;
        let mut by_track: BTreeMap<i64, Vec<i64>> = BTreeMap::new();
        for a in &self.pending[start..] {
            by_track.entry(a.track()).or_default().push(a.x());
        }
        let mut bridge_xs: Vec<Option<i64>> = vec![None];
        if by_track.len() > 1 {
            let (mut lo, mut hi) = (i64::MAX, i64::MIN);
            for &x in by_track.values().flatten() {
                lo = lo.min(x);
                hi = hi.max(x);
            }
            let (lo, hi) = if lo <= hi { (lo, hi) } else { (0, 0) };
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
            let m = board.mark();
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
                if !board.fits(self.models, Lay::M2, i, &seg) {
                    ok = false;
                    break;
                }
                board.put(Lay::M2, i, seg);
                segs.push(seg);
            }
            let m3 = bx.map(|bx| {
                let (y0, y1) = (by_track.keys().min(), by_track.keys().max());
                let (y0, y1) = (*y0.unwrap_or(&0), *y1.unwrap_or(&0));
                let ext = r.v2_w / 2 + r.v2_m3_end;
                Rect::new(bx - r.m3_w / 2, y0 - ext, bx + r.m3_w / 2, y1 + ext)
            });
            if let (true, Some(m3)) = (ok, m3) {
                ok = board.fits(self.models, Lay::M3, i, &m3)
                    && v2s.iter().all(|v| board.fits(self.models, Lay::V2, i, v));
            }
            if ok {
                if let Some(m3) = m3 {
                    board.put(Lay::M3, i, m3);
                    for v in &v2s {
                        board.put(Lay::V2, i, *v);
                    }
                    self.bridges
                        .insert(net.clone(), vec![Bridge { m3, v2: v2s }]);
                }
                self.segments.insert(net.clone(), segs);
                if self.net(i + 1, board) {
                    return true;
                }
                self.segments.remove(net);
                self.bridges.remove(net);
            }
            board.undo(&m);
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Undoing to a mark restores the board exactly, on every layer.
    #[test]
    fn undo_restores_the_board() {
        let mut b = Board::default();
        b.put(Lay::M1, 0, Rect::new(0, 0, 10, 10));
        b.put(Lay::V2, 1, Rect::new(5, 5, 7, 7));
        let before = b.on.clone();
        let m = b.mark();
        b.put(Lay::M1, 2, Rect::new(20, 0, 30, 10));
        for (k, l) in [Lay::V0, Lay::V1, Lay::Lig, Lay::M2, Lay::M3]
            .into_iter()
            .enumerate()
        {
            b.put(l, k, Rect::new(0, 0, 1, 1));
        }
        assert_ne!(b.on, before);
        b.undo(&m);
        assert_eq!(b.on, before);
    }

    #[test]
    fn choices_match_reference_sort() {
        use crate::place::{Band, Row};
        use crate::rules::Rules;
        use crate::template::Half;

        let r = Rules::asap7();
        let t = Template::dual(&r);
        let sp = Models::new(&t);
        let sites = [
            Site::Sd(Band::Lower, Row::N, 1),
            Site::Gate(Band::Lower, 2, Half::Whole),
            Site::Gate(Band::Upper, 3, Half::P),
        ];
        let nets = [("n0".to_string(), sites.to_vec())];
        let ref_choices = |tracks: &[i64], site: Site, limit: usize, used: &[i64]| {
            let natural = natural_y(&t, site);
            let mut order = tracks.to_vec();
            order.sort_by_key(|y| (y - natural).abs());
            order.truncate(limit);
            order.sort_by_key(|y| !used.contains(y));
            order
        };
        let wide_tracks: Vec<i64> = (0..40).map(|k| 180 + k * 144).collect();
        for (tracks, limit) in [
            (t.tracks(), 5),
            (t.tracks(), usize::MAX),
            (wide_tracks, usize::MAX),
        ] {
            let mode = Mode {
                tracks: limit,
                steps: 100,
            };
            let mut search = Search::new(&t, &sp, &nets, tracks.clone(), mode);
            let used = [tracks[1], tracks[tracks.len() - 2]];
            for active in [&[][..], &used[..]] {
                search.pending.clear();
                for &y in active {
                    search.pending.push(PendingAccess {
                        net: 0,
                        site: sites[0],
                        side: Side::Left,
                        shapes: t.access(sites[0], Side::Left, y),
                    });
                }
                for (j, &site) in sites.iter().enumerate() {
                    assert_eq!(
                        search.choices(0, j, 0).as_slice(),
                        ref_choices(&tracks, site, limit, active).as_slice()
                    );
                }
            }
        }
    }
}
