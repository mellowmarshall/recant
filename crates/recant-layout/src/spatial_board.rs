use crate::negotiate_net::{Pick, Weights, pair};
use crate::search::{Board, LAYS, Lay, Models, blocks};
use crate::shapes::Rect;

#[derive(Clone, Copy)]
enum Filter {
    All,
    Not(usize),
    Below(usize),
}

impl Filter {
    fn matches(self, n: usize) -> bool {
        match self {
            Filter::All => true,
            Filter::Not(skip) => n != skip,
            Filter::Below(limit) => n < limit,
        }
    }
}

pub(crate) struct SpatialLayer {
    by_y: bool,
    entries: Vec<(usize, Rect)>,
    prefix_max: Vec<i64>,
}

impl SpatialLayer {
    pub(crate) fn new(by_y: bool) -> SpatialLayer {
        SpatialLayer {
            by_y,
            entries: Vec::new(),
            prefix_max: Vec::new(),
        }
    }

    pub(crate) fn push(&mut self, net: usize, r: Rect) {
        self.entries.push((net, r));
    }

    pub(crate) fn entries(&self) -> &[(usize, Rect)] {
        &self.entries
    }

    fn key(&self, r: Rect) -> i64 {
        if self.by_y { r.y0 } else { r.x0 }
    }

    fn rebuild_prefix(&mut self) {
        self.prefix_max.clear();
        self.prefix_max.reserve(self.entries.len());
        let mut best = i64::MIN;
        for &(_, r) in &self.entries {
            let hi = if self.by_y { r.y1 } else { r.x1 };
            best = best.max(hi);
            self.prefix_max.push(best);
        }
    }

    pub(crate) fn finish(&mut self) {
        if self.by_y {
            self.entries.sort_unstable_by_key(|e| e.1.y0);
        } else {
            self.entries.sort_unstable_by_key(|e| e.1.x0);
        }
        self.rebuild_prefix();
    }

    fn finish_appended(&mut self, old_len: usize) {
        if self.entries.len() - old_len > 16 {
            self.finish();
            return;
        }
        for mut j in old_len..self.entries.len() {
            let cur = self.key(self.entries[j].1);
            while j > 0 && self.key(self.entries[j - 1].1) > cur {
                self.entries.swap(j - 1, j);
                j -= 1;
            }
        }
        self.rebuild_prefix();
    }

    pub(crate) fn visit_blockers(
        &self,
        sp: &Models,
        l: Lay,
        net: usize,
        r: &Rect,
        f: impl FnMut(usize, Rect) -> bool,
    ) -> bool {
        self.visit_filtered(sp, l, net, r, Filter::All, f)
    }

    fn visit_filtered(
        &self,
        sp: &Models,
        l: Lay,
        net: usize,
        r: &Rect,
        filter: Filter,
        mut f: impl FnMut(usize, Rect) -> bool,
    ) -> bool {
        if self.entries.is_empty() {
            return true;
        }
        let (reach_x, reach_y) = if l == Lay::Gcut {
            (0, sp.spacing(l).space.max(0))
        } else {
            let d = sp.spacing(l).max_reach();
            (d, d)
        };
        let x_lo = r.x0.saturating_sub(reach_x);
        let x_hi = r.x1.saturating_add(reach_x);
        let y_lo = r.y0.saturating_sub(reach_y);
        let y_hi = r.y1.saturating_add(reach_y);
        if self.by_y {
            let mut k = self.entries.partition_point(|e| e.1.y0 <= y_hi);
            while k > 0 {
                k -= 1;
                if self.prefix_max[k] < y_lo {
                    break;
                }
                let (n, o) = self.entries[k];
                if filter.matches(n)
                    && o.y1 >= y_lo
                    && o.x0 <= x_hi
                    && o.x1 >= x_lo
                    && blocks(sp, l, net, r, n, &o)
                    && !f(n, o)
                {
                    return false;
                }
            }
        } else {
            let mut k = self.entries.partition_point(|e| e.1.x0 <= x_hi);
            while k > 0 {
                k -= 1;
                if self.prefix_max[k] < x_lo {
                    break;
                }
                let (n, o) = self.entries[k];
                if filter.matches(n)
                    && o.x1 >= x_lo
                    && o.y0 <= y_hi
                    && o.y1 >= y_lo
                    && blocks(sp, l, net, r, n, &o)
                    && !f(n, o)
                {
                    return false;
                }
            }
        }
        true
    }

    fn any_blocks(&self, sp: &Models, l: Lay, net: usize, r: &Rect) -> bool {
        !self.visit_blockers(sp, l, net, r, |_, _| false)
    }
}

fn net_layers() -> [SpatialLayer; LAYS] {
    std::array::from_fn(|k| SpatialLayer::new(k == Lay::M2 as usize))
}

pub(crate) struct SpatialBoard {
    rails: [SpatialLayer; LAYS],
    nets: [SpatialLayer; LAYS],
    base_nets: Option<[SpatialLayer; LAYS]>,
    n_nets: usize,
}

impl SpatialBoard {
    pub(crate) fn new(base: &Board, n_nets: usize) -> SpatialBoard {
        let mut rails: [SpatialLayer; LAYS] = std::array::from_fn(|k| {
            SpatialLayer::new(k == Lay::M1 as usize || k == Lay::M2 as usize)
        });
        let nets = net_layers();
        let mut base_nets: Option<[SpatialLayer; LAYS]> = None;
        for (l, shapes) in base.layers().iter().enumerate() {
            for &(n, r) in shapes {
                if n >= n_nets {
                    rails[l].push(n, r);
                } else {
                    base_nets.get_or_insert_with(net_layers)[l].push(n, r);
                }
            }
        }
        for layer in &mut rails {
            layer.finish();
        }
        if let Some(bn) = &mut base_nets {
            for layer in bn {
                layer.finish();
            }
        }
        SpatialBoard {
            rails,
            nets,
            base_nets,
            n_nets,
        }
    }

    pub(crate) fn set_pick(&mut self, net: usize, pick: &Pick) {
        debug_assert!(net < self.n_nets);
        let mut dirty = [false; LAYS];
        let mut old_len = [0usize; LAYS];
        for (idx, layer) in self.nets.iter_mut().enumerate() {
            let before = layer.entries.len();
            layer.entries.retain(|&(n, _)| n != net);
            old_len[idx] = layer.entries.len();
            dirty[idx] = old_len[idx] != before;
        }
        pick.for_each_shape(|l, r| {
            let idx = l as usize;
            self.nets[idx].push(net, r);
            dirty[idx] = true;
        });
        for (idx, layer) in self.nets.iter_mut().enumerate() {
            if dirty[idx] {
                layer.finish_appended(old_len[idx]);
            }
        }
    }

    pub(crate) fn price_against(
        &self,
        sp: &Models,
        l: Lay,
        net: usize,
        r: &Rect,
        weight: &[u64],
        shapes: &Weights,
    ) -> Option<u64> {
        debug_assert_eq!(weight.len(), self.n_nets);
        let idx = l as usize;
        if self.rails[idx].any_blocks(sp, l, net, r) {
            return None;
        }
        let mut total = 0u64;
        let no_shapes = shapes.is_empty();
        let ok = {
            let mut accum = |n: usize, o: Rect| {
                let Some(&j) = weight.get(n) else {
                    return false;
                };
                let w = if no_shapes {
                    0
                } else {
                    shapes.get(&pair(l, *r, o)).copied().unwrap_or(0)
                };
                total += j + w;
                true
            };
            let skip = Filter::Not(net);
            if !self.nets[idx].visit_filtered(sp, l, net, r, skip, &mut accum) {
                false
            } else if let Some(bn) = &self.base_nets {
                bn[idx].visit_blockers(sp, l, net, r, &mut accum)
            } else {
                true
            }
        };
        ok.then_some(total)
    }

    pub(crate) fn visit_clashes(
        &self,
        sp: &Models,
        picks: &[Option<Pick>],
        mut f: impl FnMut(usize, usize, Lay, Rect, Rect),
    ) {
        for (i, pick) in picks.iter().enumerate().skip(1) {
            let Some(p) = pick else {
                continue;
            };
            let below = Filter::Below(i);
            p.for_each_shape(|l, s| {
                self.nets[l as usize].visit_filtered(sp, l, i, &s, below, |j, o| {
                    f(i, j, l, s, o);
                    true
                });
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::place::{Band, Row};
    use crate::route::Bridge;
    use crate::rules::Rules;
    use crate::schematic::VDD;
    use crate::template::{AccessShapes, Half, Side, Site, Template};

    fn ref_price(
        board: &Board,
        sp: &Models,
        l: Lay,
        net: usize,
        r: &Rect,
        weight: &[u64],
        shapes: &Weights,
    ) -> Option<u64> {
        let mut v = Some(0u64);
        for (n, o) in board.blockers(sp, l, net, r) {
            let w = shapes.get(&pair(l, *r, o)).copied().unwrap_or(0);
            v = v.and_then(|c| weight.get(n).map(|j| c + j + w));
        }
        v
    }

    #[test]
    fn spatial_board_matches_linear_blockers_and_rail_exit() {
        let r = Rules::asap7();
        let t = Template::dual(&r);
        let sp = Models::new(&t);
        let n_nets = 4usize;
        let width = 8 * r.cpp;
        let mut base = Board::default();
        for (y, name) in t.rails() {
            let rid = n_nets + usize::from(name == VDD);
            base.put(Lay::M1, rid, t.rail(y, width));
            base.put(Lay::M2, rid, t.followpin(y, width));
        }
        let tie_v0 = Rect::square(t.x_sd(2), t.tie_y(Row::N), r.v0_w);
        base.put(Lay::Gcut, n_nets, t.mid_cut_at(Band::Lower, 2));
        base.put(Lay::Gcut, n_nets, t.mid_cut_at(Band::Upper, 4));
        base.put(Lay::V0, n_nets, tie_v0);

        let tracks = t.tracks();
        let mut picks: Vec<Option<Pick>> = vec![None; n_nets];
        let s0 = Site::Gate(Band::Lower, 1, Half::Whole);
        let s1 = Site::Sd(Band::Lower, Row::N, 3);
        let s2 = Site::Gate(Band::Upper, 4, Half::P);
        let a0 = t.access(s0, Side::Left, tracks[2]);
        let a1 = t.access(s1, Side::Left, tracks[4]);
        let a2 = t.access(s2, Side::Right, tracks[15]);
        let short_m1 = Rect::new(600, 500, 600 + r.m1_w, 500 + r.m1_long - 4);
        let seg2 = Rect::new(600, tracks[4] - r.m2_w / 2, 680, tracks[4] + r.m2_w / 2);
        let pin_m3 = Rect::new(500, tracks[6] - 80, 500 + r.m3_w, tracks[6] + 80);
        picks[0] = Some(Pick {
            accesses: vec![(s0, Side::Left, a0)],
            segments: vec![
                t.track_segment(tracks[2], &[100, 900]),
                t.track_segment(tracks[6], &[200, 1400]),
            ],
            bridges: vec![Bridge {
                m3: Rect::new(300, tracks[2] - 40, 300 + r.m3_w, tracks[6] + 40),
                v2: vec![
                    Rect::square(300 + r.m3_w / 2, tracks[2], r.v2_w),
                    Rect::square(300 + r.m3_w / 2, tracks[6], r.v2_w),
                ],
            }],
            pin: vec![(Lay::M3, pin_m3)],
        });
        picks[1] = Some(Pick {
            accesses: vec![(s1, Side::Left, a1)],
            segments: vec![t.track_segment(tracks[4], &[400, 1200])],
            bridges: Vec::new(),
            pin: Vec::new(),
        });
        picks[2] = Some(Pick {
            accesses: vec![
                (s2, Side::Right, a2),
                (
                    Site::Sd(Band::Lower, Row::P, 2),
                    Side::Left,
                    AccessShapes {
                        m1: short_m1,
                        v0: Rect::square(609, 510, r.v0_w),
                        v1: Rect::square(609, 550, r.v1_w),
                        lig: Some(Rect::new(600, 500, 660, 500 + r.lig_w)),
                    },
                ),
            ],
            segments: vec![seg2],
            bridges: Vec::new(),
            pin: Vec::new(),
        });

        let mut spatial = SpatialBoard::new(&base, n_nets);
        for (j, pick) in picks.iter().enumerate() {
            if let Some(p) = pick {
                spatial.set_pick(j, p);
            }
        }
        let skip = 3usize;
        let ref_boards: Vec<Board> = (0..n_nets)
            .map(|net| {
                let mut b = base.clone();
                for (j, pick) in picks.iter().enumerate() {
                    if j == net {
                        continue;
                    }
                    if let Some(p) = pick {
                        for (l, s) in p.shapes() {
                            b.put(l, j, s);
                        }
                    }
                }
                b
            })
            .collect();

        let weight = [3u64, 7, 11, 13];
        let m1_x = short_m1.x1 + r.m1_tip_space;
        let pad_hit = Rect::new(m1_x - 1, short_m1.y0, m1_x - 1 + r.m1_w, short_m1.y1);
        let pad_clear = Rect::new(m1_x, short_m1.y0, m1_x + r.m1_w, short_m1.y1);
        let mut pair_weights = Weights::default();
        pair_weights.insert(pair(Lay::M1, pad_hit, short_m1), 29);

        let cut = t.mid_cut_at(Band::Lower, 2);
        let m3_x = 300 + r.m3_w + r.m3_space;
        let m2_x = 680 + r.m2_tip_space;
        let (m2_y0, m2_y1) = (tracks[4] - r.m2_w / 2, tracks[4] + r.m2_w / 2);
        let gcut_y = cut.y1 + r.lig_gcut_space;
        let probes = [
            (Lay::M1, pad_hit),
            (Lay::M1, pad_clear),
            (Lay::M1, t.rail(0, 120)),
            (Lay::M1, Rect::new(600, -10, 600 + r.m1_w, 520)),
            (Lay::M2, t.followpin(0, 120)),
            (Lay::M2, Rect::new(m2_x - 1, m2_y0, m2_x + 79, m2_y1)),
            (Lay::M2, Rect::new(m2_x, m2_y0, m2_x + 80, m2_y1)),
            (Lay::M2, t.track_segment(tracks[2], &[150, 450])),
            (Lay::M2, t.track_segment(tracks[5], &[150, 450])),
            (
                Lay::M3,
                Rect::new(m3_x - 1, tracks[3], m3_x - 1 + r.m3_w, tracks[5]),
            ),
            (
                Lay::M3,
                Rect::new(m3_x, tracks[3], m3_x + r.m3_w, tracks[5]),
            ),
            (Lay::V0, tie_v0),
            (
                Lay::V0,
                Rect::square(609 + r.v0_w + r.v0_space - 1, 510, r.v0_w),
            ),
            (Lay::V1, Rect::square(609, 550, r.v1_w)),
            (Lay::V2, Rect::square(300 + r.m3_w / 2, tracks[2], r.v2_w)),
            (
                Lay::Lig,
                Rect::new(660 + r.lig_tip_space - 1, 500, 720, 500 + r.lig_w),
            ),
            (
                Lay::Lig,
                Rect::new(660 + r.lig_tip_space, 500, 720, 500 + r.lig_w),
            ),
            (
                Lay::Gcut,
                Rect::new(cut.x1, gcut_y - 1, cut.x1 + 40, gcut_y + 20),
            ),
            (
                Lay::Gcut,
                Rect::new(cut.x1, gcut_y, cut.x1 + 40, gcut_y + 20),
            ),
            (
                Lay::Gcut,
                Rect::new(cut.x0 + 4, gcut_y - 1, cut.x1 - 4, gcut_y + 20),
            ),
        ];

        let empty_weights = Weights::default();
        for weights in [&empty_weights, &pair_weights] {
            for (net, ref_board) in ref_boards.iter().enumerate() {
                for &(l, rect) in &probes {
                    let want = ref_price(ref_board, &sp, l, net, &rect, &weight, weights);
                    let got = spatial.price_against(&sp, l, net, &rect, &weight, weights);
                    assert_eq!(got, want, "layer {l:?} net {net} rect {rect:?}");
                }
            }
        }
        let hit = spatial.price_against(&sp, Lay::M1, skip, &pad_hit, &weight, &pair_weights);
        assert!(hit.expect("clashes with short_m1") >= 11 + 29);
        let both = Rect::new(600, -10, 600 + r.m1_w, 520);
        let rail_m1 = spatial.price_against(&sp, Lay::M1, skip, &both, &weight, &pair_weights);
        assert_eq!(rail_m1, None);
        let fp = t.followpin(0, 120);
        let rail_m2 = spatial.price_against(&sp, Lay::M2, skip, &fp, &weight, &pair_weights);
        assert_eq!(rail_m2, None);
    }
}
