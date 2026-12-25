use std::collections::HashMap;
use std::hash::BuildHasherDefault;

use crate::negotiate_net::FastHash;
use crate::search::{LAYS, Lay, Models, blocks};
use crate::shapes::Rect;
use crate::spatial_board::SpatialLayer;

pub(crate) struct HistoryBoard {
    layers: [SpatialLayer; LAYS],
    dirty: [bool; LAYS],
    weight: Vec<u64>,
    at: HashMap<(Lay, Rect), usize, BuildHasherDefault<FastHash>>,
}

impl Default for HistoryBoard {
    fn default() -> HistoryBoard {
        HistoryBoard {
            layers: std::array::from_fn(|k| SpatialLayer::new(k == Lay::M2 as usize)),
            dirty: [false; LAYS],
            weight: Vec::new(),
            at: HashMap::default(),
        }
    }
}

impl HistoryBoard {
    pub(crate) fn add(&mut self, n: usize, l: Lay, s: Rect) {
        if self.weight.is_empty() {
            self.weight = vec![0; n + 2];
        }
        let idx = l as usize;
        let k = *self.at.entry((l, s)).or_insert_with(|| {
            let id = self.weight.len();
            self.layers[idx].push(id, s);
            self.dirty[idx] = true;
            self.weight.push(0);
            id
        });
        self.weight[k] += 1;
    }

    pub(crate) fn rebuild(&mut self) {
        for (layer, dirty) in self.layers.iter_mut().zip(&mut self.dirty) {
            if *dirty {
                layer.finish();
                *dirty = false;
            }
        }
    }

    pub(crate) fn clash_cost(&self, sp: &Models, l: Lay, net: usize, r: &Rect) -> u64 {
        let idx = l as usize;
        let mut total = 0u64;
        if self.dirty[idx] {
            for &(k, o) in self.layers[idx].entries() {
                if blocks(sp, l, net, r, k, &o) {
                    total += self.weight[k];
                }
            }
        } else {
            self.layers[idx].visit_blockers(sp, l, net, r, |k, _| {
                total += self.weight[k];
                true
            });
        }
        total
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::place::Band;
    use crate::rules::Rules;
    use crate::search::Board;
    use crate::template::Template;

    #[test]
    fn history_board_matches_linear_clash_cost() {
        let r = Rules::asap7();
        let t = Template::dual(&r);
        let sp = Models::new(&t);
        let n = 4usize;
        let tracks = t.tracks();
        let short_m1 = Rect::new(100, 200, 100 + r.m1_w, 200 + r.m1_long - 4);
        let entries = [
            (Lay::M1, short_m1, 2usize),
            (Lay::M1, Rect::new(700, 200, 700 + r.m1_w, 500), 1),
            (Lay::M2, t.track_segment(tracks[2], &[100, 900]), 3),
            (Lay::M2, t.track_segment(tracks[3], &[200, 800]), 1),
            (Lay::M2, t.track_segment(tracks[10], &[100, 900]), 2),
            (
                Lay::M3,
                Rect::new(400, tracks[2], 400 + r.m3_w, tracks[8]),
                2,
            ),
            (Lay::V0, Rect::square(300, 400, r.v0_w), 1),
            (Lay::V1, Rect::square(300, tracks[2], r.v1_w), 2),
            (
                Lay::V2,
                Rect::square(400 + r.m3_w / 2, tracks[2], r.v2_w),
                1,
            ),
            (Lay::Lig, Rect::new(250, 350, 310, 350 + r.lig_w), 2),
            (Lay::Gcut, t.mid_cut_at(Band::Lower, 2), 1),
        ];

        let mut hist = HistoryBoard::default();
        let mut ref_board = Board::default();
        let mut ref_weight = vec![0u64; n + 2];
        let mut ref_at: HashMap<(Lay, Rect), usize> = HashMap::new();
        for &(l, rect, count) in &entries {
            for _ in 0..count {
                hist.add(n, l, rect);
                let k = *ref_at.entry((l, rect)).or_insert_with(|| {
                    ref_board.put(l, ref_weight.len(), rect);
                    ref_weight.push(0);
                    ref_weight.len() - 1
                });
                ref_weight[k] += 1;
            }
        }

        let m3_x = 400 + r.m3_w + r.m3_space;
        let v2_x = 400 + r.m3_w / 2 + r.v2_w + r.v2_space - 1;
        let probes = [
            (
                Lay::M1,
                Rect::new(
                    short_m1.x1 + r.m1_tip_space - 1,
                    short_m1.y0,
                    short_m1.x1 + r.m1_tip_space - 1 + r.m1_w,
                    short_m1.y1,
                ),
            ),
            (
                Lay::M1,
                Rect::new(
                    short_m1.x1 + r.m1_tip_space,
                    short_m1.y0,
                    short_m1.x1 + r.m1_tip_space + r.m1_w,
                    short_m1.y1,
                ),
            ),
            (Lay::M2, t.track_segment(tracks[2], &[150, 450])),
            (Lay::M2, t.track_segment(tracks[4], &[150, 450])),
            (Lay::M2, t.track_segment(tracks[10], &[300, 600])),
            (
                Lay::M3,
                Rect::new(m3_x - 1, tracks[3], m3_x - 1 + r.m3_w, tracks[6]),
            ),
            (
                Lay::V0,
                Rect::square(300 + r.v0_w + r.v0_space - 1, 400, r.v0_w),
            ),
            (Lay::V1, Rect::square(300, tracks[2], r.v1_w)),
            (Lay::V2, Rect::square(v2_x, tracks[2], r.v2_w)),
            (
                Lay::Lig,
                Rect::new(310 + r.lig_tip_space - 1, 350, 360, 350 + r.lig_w),
            ),
            (Lay::Gcut, t.mid_cut_at(Band::Lower, 2)),
        ];

        for rebuilt in [false, true] {
            if rebuilt {
                hist.rebuild();
            }
            for &(l, rect) in &probes {
                let want = ref_board
                    .clash_cost(&sp, l, 0, &rect, &ref_weight)
                    .unwrap_or(0);
                let got = hist.clash_cost(&sp, l, 0, &rect);
                assert_eq!(got, want, "rebuilt={rebuilt} layer {l:?} rect {rect:?}");
            }
            assert_eq!(hist.clash_cost(&sp, Lay::M1, 0, &probes[0].1), 2);
            assert_eq!(hist.clash_cost(&sp, Lay::M1, 0, &probes[1].1), 0);
        }
    }
}
