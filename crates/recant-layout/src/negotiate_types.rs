use std::collections::HashMap;
use std::hash::BuildHasherDefault;

use crate::negotiate_net::{Cost, FastHash, NetRoute, Score};
use crate::route::Bridge;
use crate::rules::Rules;
use crate::search::{Board, Lay};
use crate::shapes::Rect;
use crate::template::{AccessShapes, Side, Template};

pub(crate) type CostCache = HashMap<(Lay, Rect), Option<Cost>, BuildHasherDefault<FastHash>>;

pub(crate) type DropPlace = (i64, [(Lay, Rect); 2], Cost);

pub(crate) type State<'a> = (Cost, usize, Vec<(usize, &'a Opt)>, Board);

pub(crate) fn plus(a: Cost, b: Cost) -> Cost {
    (a.0 + b.0, a.1 + b.1)
}

pub(crate) fn add(a: Score, b: Score) -> Score {
    (a.0 + b.0, a.1 + b.1, a.2 + b.2, a.3 + b.3)
}

pub(crate) struct Opt {
    pub(crate) y: i64,
    pub(crate) side: Side,
    pub(crate) shapes: AccessShapes,
    pub(crate) cost: Cost,
}

impl Opt {
    pub(crate) fn x(&self) -> i64 {
        (self.shapes.v1.x0 + self.shapes.v1.x1) / 2
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Cluster {
    pub(crate) seg: Rect,
    pub(crate) m3: Rect,
    pub(crate) v2: [Rect; 2],
    pub(crate) clash: Cost,
}

impl Cluster {
    pub(crate) fn geom(
        t: &Template,
        lo: i64,
        hi: i64,
        y: i64,
        spine: i64,
        bx: i64,
    ) -> (Rect, Rect, [Rect; 2]) {
        let r = &t.r;
        let seg = t.track_segment(y, &[lo.min(bx), hi.max(bx)]);
        let ext = r.v2_w / 2 + r.v2_m3_end;
        let (y0, y1) = (y.min(spine), y.max(spine));
        let m3 = Rect::new(bx - r.m3_w / 2, y0 - ext, bx + r.m3_w / 2, y1 + ext);
        let v2 = [Rect::square(bx, y, r.v2_w), Rect::square(bx, spine, r.v2_w)];
        (seg, m3, v2)
    }

    pub(crate) fn raw_shapes(seg: Rect, m3: Rect, v2: [Rect; 2]) -> [(Lay, Rect); 4] {
        [
            (Lay::M2, seg),
            (Lay::M3, m3),
            (Lay::V2, v2[0]),
            (Lay::V2, v2[1]),
        ]
    }

    pub(crate) fn shapes(&self) -> [(Lay, Rect); 4] {
        Cluster::raw_shapes(self.seg, self.m3, self.v2)
    }

    pub(crate) fn score(&self) -> Score {
        (self.clash.0, self.clash.1, 1, self.seg.w() + self.m3.h())
    }

    pub(crate) fn bridge(&self) -> Bridge {
        Bridge {
            m3: self.m3,
            v2: self.v2.to_vec(),
        }
    }
}

pub(crate) struct M3Tracks {
    offset: i64,
    pitch: i64,
    mid: i64,
    k_lo: i64,
    k_hi: i64,
    left: i64,
    right: i64,
}

impl M3Tracks {
    pub(crate) fn new(r: &Rules, lo: i64, hi: i64) -> M3Tracks {
        let offset = r.m3_track_offset;
        let pitch = r.m3_track_pitch;
        let mid = (lo + hi) / 2;
        let k_lo = ((lo - r.cpp - offset).div_euclid(pitch) + 1).max(0);
        let k_hi = (hi + r.cpp - offset).div_euclid(pitch);
        let k_mid = (mid - offset).div_euclid(pitch);
        M3Tracks {
            offset,
            pitch,
            mid,
            k_lo,
            k_hi,
            left: k_mid.min(k_hi),
            right: (k_mid + 1).max(k_lo),
        }
    }
}

impl Iterator for M3Tracks {
    type Item = i64;

    fn next(&mut self) -> Option<i64> {
        let has_l = self.left >= self.k_lo;
        let has_r = self.right <= self.k_hi;
        let pick_left = match (has_l, has_r) {
            (false, false) => return None,
            (true, false) => true,
            (false, true) => false,
            (true, true) => {
                let x_l = self.offset + self.left * self.pitch;
                let x_r = self.offset + self.right * self.pitch;
                self.mid - x_l <= x_r - self.mid
            }
        };
        if pick_left {
            let x = self.offset + self.left * self.pitch;
            self.left -= 1;
            Some(x)
        } else {
            let x = self.offset + self.right * self.pitch;
            self.right += 1;
            Some(x)
        }
    }
}

impl NetRoute<'_> {
    pub(crate) fn drop_place(&mut self, own: &Board, spine: i64, xs: &[i64]) -> Option<DropPlace> {
        let r = &self.t.r;
        let (lo, hi) = (*xs.iter().min()?, *xs.iter().max()?);
        let reach = r.m4_pitch / 2 + r.m4_w / 2 + r.v3_m3_end;
        let mut best: Option<DropPlace> = None;
        for x in M3Tracks::new(r, lo, hi) {
            self.tries += 1;
            let m3 = Rect::new(x - r.m3_w / 2, spine - reach, x + r.m3_w / 2, spine + reach);
            let shapes = [(Lay::V2, Rect::square(x, spine, r.v2_w)), (Lay::M3, m3)];
            if !(shapes.iter()).all(|(l, s)| own.fits(self.models, *l, self.i, s)) {
                continue;
            }
            let Some(c) = self.price(&shapes) else {
                continue;
            };
            if best.as_ref().is_none_or(|b| c < b.2) {
                best = Some((x, shapes, c));
                if c == (0, 0) {
                    break;
                }
            }
        }
        best
    }

    pub(crate) fn split(
        &mut self,
        own: &mut Board,
        xs: &[i64],
        y: i64,
        spine: i64,
    ) -> Option<Vec<Cluster>> {
        let m = xs.len();
        let mut dp: Vec<Option<(Score, Vec<Cluster>)>> = vec![None; m + 1];
        dp[0] = Some(((0, 0, 0, 0), Vec::new()));
        for b in 1..=m {
            for a in 0..b {
                let Some((base_score, prev)) = dp[a].as_ref() else {
                    continue;
                };
                let base_score = *base_score;
                let mark = own.mark();
                for c in prev {
                    for (l, r) in c.shapes() {
                        own.put(l, self.i, r);
                    }
                }
                let c = self.cluster(own, &xs[a..b], y, spine);
                own.undo(&mark);
                let Some(c) = c else {
                    continue;
                };
                let s = add(base_score, c.score());
                if dp[b].as_ref().is_none_or(|d| s < d.0) {
                    let v = {
                        let prev = &dp[a].as_ref().expect("dp[a] present").1;
                        let mut v = Vec::with_capacity(prev.len() + 1);
                        v.extend_from_slice(prev);
                        v.push(c);
                        v
                    };
                    dp[b] = Some((s, v));
                }
            }
        }
        dp.pop().flatten().map(|(_, v)| v)
    }

    pub(crate) fn cluster(
        &mut self,
        own: &Board,
        xs: &[i64],
        y: i64,
        spine: i64,
    ) -> Option<Cluster> {
        let r = &self.t.r;
        let (lo, hi) = (xs[0], xs[xs.len() - 1]);
        let mut best: Option<Cluster> = None;
        for bx in M3Tracks::new(r, lo, hi) {
            self.tries += 1;
            let Some(c) = self.cluster_at(xs, y, spine, bx) else {
                continue;
            };
            let fits = (c.shapes().iter()).all(|(l, s)| own.fits(self.models, *l, self.i, s));
            if fits && best.as_ref().is_none_or(|b| c.score() < b.score()) {
                let done = c.clash == (0, 0) && (lo..=hi).contains(&bx);
                best = Some(c);
                if done {
                    break;
                }
            }
        }
        best
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history_board::HistoryBoard;
    use crate::negotiate_net::{Pick, Weights};
    use crate::place::{Band, Row};
    use crate::schematic::VDD;
    use crate::search::Models;
    use crate::spatial_board::SpatialBoard;
    use crate::template::{Half, Site};

    fn ref_split(
        net: &mut NetRoute<'_>,
        own: &mut Board,
        xs: &[i64],
        y: i64,
        spine: i64,
    ) -> Option<Vec<Cluster>> {
        let m = xs.len();
        let mut dp: Vec<Option<(Score, Vec<Cluster>)>> = vec![None; m + 1];
        dp[0] = Some(((0, 0, 0, 0), Vec::new()));
        for b in 1..=m {
            for a in 0..b {
                let Some((s, prev)) = dp[a].clone() else {
                    continue;
                };
                let mark = own.mark();
                for c in &prev {
                    for (l, r) in c.shapes() {
                        own.put(l, net.i, r);
                    }
                }
                let c = net.cluster(own, &xs[a..b], y, spine);
                own.undo(&mark);
                let Some(c) = c else {
                    continue;
                };
                let s = add(s, c.score());
                if dp[b].as_ref().is_none_or(|d| s < d.0) {
                    let mut v = prev;
                    v.push(c);
                    dp[b] = Some((s, v));
                }
            }
        }
        dp.pop().flatten().map(|(_, v)| v)
    }

    #[test]
    fn split_and_stub_cost_match_reference() {
        let r = Rules::asap7();
        let t = Template::placed(&r, 2);
        let sp = Models::new(&t);
        let n_nets = 3usize;
        let width = 8 * r.cpp;
        let mut base = Board::default();
        for (y, name) in t.rails() {
            let rid = n_nets + usize::from(name == VDD);
            base.put(Lay::M1, rid, t.rail(y, width));
            base.put(Lay::M2, rid, t.followpin(y, width));
        }
        let tracks: Vec<i64> = t
            .tracks()
            .into_iter()
            .filter(|&y| base.fits(&sp, Lay::M2, 0, &t.track_segment(y, &[0])))
            .collect();
        let y = tracks[0];
        let spine = *tracks.last().expect("spine");
        let blocker_x = r.m3_track_offset + 5 * r.m3_track_pitch;
        let gate_site = Site::Gate(Band::Lower, 2, Half::Whole);
        let gate_acc = t.access(gate_site, Side::Left, y);
        let pick = Pick {
            accesses: vec![(gate_site, Side::Left, gate_acc)],
            segments: vec![t.track_segment(y, &[blocker_x - 36, blocker_x + 36])],
            bridges: vec![Bridge {
                m3: Rect::new(
                    blocker_x - r.m3_w / 2,
                    y - 40,
                    blocker_x + r.m3_w / 2,
                    spine + 40,
                ),
                v2: vec![
                    Rect::square(blocker_x, y, r.v2_w),
                    Rect::square(blocker_x, spine, r.v2_w),
                ],
            }],
            pin: vec![(Lay::V2, Rect::square(blocker_x, spine, r.v2_w))],
        };

        let mut others = SpatialBoard::new(&base, n_nets);
        others.set_pick(1, &pick);
        let mut history = HistoryBoard::default();
        history.add(n_nets, Lay::M2, t.track_segment(y, &[blocker_x]));
        history.rebuild();

        let weight = [1u64, 5, 1];
        let shapes = Weights::default();
        let sites = [
            Site::Sd(Band::Lower, Row::N, 1),
            Site::Sd(Band::Lower, Row::N, 4),
        ];
        let xs = [t.x_sd(1), t.x_sd(2), t.x_sd(4), t.x_sd(6)];

        let mut cache_opt = CostCache::default();
        cache_opt.insert((Lay::M1, Rect::new(0, 0, 1, 1)), Some((999, 999)));
        let mut cache_ref = CostCache::default();
        let mut net_opt = NetRoute::new(
            &t,
            &sp,
            (0, false),
            &sites,
            (&others, &history),
            (&weight, &shapes),
            &mut cache_opt,
        );
        let mut net_ref = NetRoute::new(
            &t,
            &sp,
            (0, false),
            &sites,
            (&others, &history),
            (&weight, &shapes),
            &mut cache_ref,
        );
        let mut own_opt = Board::default();
        let mut own_ref = Board::default();
        let mark_before = own_opt.mark();
        let got = net_opt.split(&mut own_opt, &xs, y, spine);
        let want = ref_split(&mut net_ref, &mut own_ref, &xs, y, spine);
        assert!(got.is_some());
        assert_eq!(got, want);
        assert_eq!(net_opt.tries, net_ref.tries);
        assert_eq!(own_opt.mark(), mark_before);

        for k in [0i64, 2, 5, 8] {
            let bx = r.m3_track_offset + k * r.m3_track_pitch;
            let t0 = net_opt.tries;
            let got_cost = net_opt.stub_cost(xs[0], y, spine, bx);
            let dt_opt = net_opt.tries - t0;
            let t1 = net_ref.tries;
            let (seg, m3, v2) = Cluster::geom(&t, xs[0], xs[0], y, spine, bx);
            let want_cost = net_ref.price(&[
                (Lay::M2, seg),
                (Lay::M3, m3),
                (Lay::V2, v2[0]),
                (Lay::V2, v2[1]),
            ]);
            let dt_ref = net_ref.tries - t1;
            assert_eq!(got_cost, want_cost);
            assert_eq!(dt_opt, dt_ref);
        }

        let mut collected = Vec::new();
        pick.for_each_shape(|l, rect| collected.push((l, rect)));
        assert_eq!(collected, pick.shapes());
    }

    #[test]
    fn m3_tracks_matches_reference_sort() {
        let r = Rules::asap7();
        let o = r.m3_track_offset;
        let p = r.m3_track_pitch;
        let spans = [
            (-500, -400),
            (-500, -100),
            (0, 0),
            (o, o),
            (o + p, o + p),
            (o + 2 * p, o + 3 * p),
            (o + 2 * p + 1, o + 3 * p),
            (o + 2 * p, o + 3 * p - 1),
            (o + 3 * p, o + 7 * p),
            (o + 3 * p + p / 2, o + 3 * p + p / 2),
            (10, 1200),
            (300, 3600),
        ];
        for (lo, hi) in spans {
            let mid = (lo + hi) / 2;
            let k_lo = ((lo - r.cpp - o).div_euclid(p) + 1).max(0);
            let k_hi = (hi + r.cpp - o).div_euclid(p);
            let mut want: Vec<i64> = (k_lo..=k_hi).map(|k| o + k * p).collect();
            want.sort_by_key(|x| ((x - mid).abs(), *x));
            let got: Vec<i64> = M3Tracks::new(&r, lo, hi).collect();
            assert_eq!(got, want, "lo={lo} hi={hi}");
        }
    }
}
