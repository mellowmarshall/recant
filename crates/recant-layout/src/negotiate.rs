//! Negotiated routing, the fallback of [`crate::route`] when its
//! depth-first searches fail: each net in turn is rerouted alone against
//! the others' present routings, and may clash with them at a cost; the
//! cost of a clash grows every round it remains, so the net that needs a
//! place most keeps it and the others move (rip-up and reroute, as in the
//! breakout method of weighted constraints). A clash costs the weight of
//! its pair of nets and the weight of its pair of shapes: the first
//! grows wherever the two nets clash, so two nets that keep clashing
//! part; the second only where they clash, so a net whose every place
//! clashes with one other net leaves the place they have clashed in most
//! for a fresh one, and the other net can take it. The places shapes have
//! clashed (the history) break ties between routings of equal clash cost
//! ([`crate::negotiate_net::Cost`]): a routing with no present clash
//! beats any with one, whatever its history.
//!
//! A [`Sweep`] reroutes every net each round, and if that stalls, a second
//! negotiation from scratch reroutes each round only the nets of the last
//! round's clashes: the AND, OR and latch route on the first; the 96-FET
//! XOR and mux stage cells ([`crate::stage_cell`]) on the second, where
//! rerouting every net moves nets far from the clashes into places the
//! clashing nets need.
//!
//! A net's routing is a spine and its bridged clusters
//! ([`crate::negotiate_net`]). No M1 strip
//! crosses a rail, so a placed cell's net with accesses on both sides of
//! the VDD rail needs a bridge, and a 4-row cell's upper tracks are
//! reached by bridges only. The rails, their M2 followpins and their ties
//! are fixed: nothing may clash with them. A net's own shapes keep the
//! spacing model as in the search ([`crate::search::Board::fits`]). A
//! negotiation ends when no two nets clash, or fails after [`ROUNDS`]
//! rounds, or [`STALL`] with no fewer clashes (a work budget).

use std::collections::BTreeMap;

use crate::history_board::HistoryBoard;
use crate::negotiate_net::{NetRoute, Pick, Weights, pair};
use crate::negotiate_types::CostCache;
use crate::route::{Access, Bridge};
use crate::search::{Board, Lay, Models};
use crate::shapes::Rect;
use crate::spatial_board::SpatialBoard;
use crate::template::{Site, Template};

/// The most rounds of a negotiation before it gives up.
pub const ROUNDS: usize = 300;

/// A negotiation also gives up after this many rounds with no fewer
/// clashes than the fewest yet.
pub const STALL: usize = 100;

/// The nets a round reroutes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sweep {
    /// Every net.
    All,
    /// The nets of the last round's clashes (every net in the first).
    Clashing,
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
    /// Whether each net is a port (its routing keeps a drop place,
    /// [`NetRoute::pin`]).
    pub ports: &'a [bool],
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
    /// Route every net, by [`Sweep::All`] and then [`Sweep::Clashing`],
    /// or say how many clashes each left. Adds its work to `tries`: each
    /// way an access tries, each bridge place tried and each shape priced
    /// against the other nets.
    pub fn route(&self, tries: &mut u64) -> Result<Routed, String> {
        let mut errors = Vec::new();
        for sweep in [Sweep::All, Sweep::Clashing] {
            match self.negotiate(sweep, tries) {
                Ok(r) => return Ok(r),
                Err(e) => errors.push(format!("{sweep:?}: {e}")),
            }
        }
        Err(format!("negotiated: {}", errors.join("; ")))
    }

    /// One negotiation rerouting the nets of `sweep` each round.
    pub(crate) fn negotiate(&self, sweep: Sweep, tries: &mut u64) -> Result<Routed, String> {
        let n = self.nets.len();
        let mut weight = vec![vec![1u64; n]; n];
        let mut shapes = Weights::default();
        let mut history = HistoryBoard::default();
        let mut others = SpatialBoard::new(self.base, n);
        let mut known = CostCache::default();
        let mut picks: Vec<Option<Pick>> = vec![None; n];
        let (mut fewest, mut since) = (usize::MAX, 0);
        let mut moving: Vec<usize> = (0..n).collect();
        for round in 0..ROUNDS {
            for &i in &moving {
                let sites = &self.nets[i].1;
                let w = (&weight[i][..], &shapes);
                let me = (i, self.ports[i]);
                let p = {
                    let mut net = NetRoute::new(
                        self.t,
                        self.models,
                        me,
                        sites,
                        (&others, &history),
                        w,
                        &mut known,
                    );
                    let p = net.route();
                    *tries += net.tries;
                    p
                };
                let (_, p) =
                    p.ok_or_else(|| format!("{}: no routing clear of the rails", self.nets[i].0))?;
                if picks[i].as_ref() != Some(&p) {
                    others.set_pick(i, &p);
                    picks[i] = Some(p);
                }
            }
            let clashes = self.clashes(&picks, &others);
            if clashes.is_empty() {
                return Ok(self.routed(picks));
            }
            if clashes.len() < fewest {
                (fewest, since) = (clashes.len(), round);
            } else if round - since >= STALL {
                return Err(format!(
                    "{fewest} clashes at the fewest, none fewer in {STALL} rounds"
                ));
            }
            if sweep == Sweep::Clashing {
                moving = (0..n)
                    .filter(|i| clashes.iter().any(|c| c.0 == *i || c.1 == *i))
                    .collect();
            }
            for (i, j, l, a, b) in clashes {
                weight[i][j] += 1;
                weight[j][i] += 1;
                *shapes.entry(pair(l, a, b)).or_insert(0) += 1;
                history.add(n, l, a);
                history.add(n, l, b);
            }
            history.rebuild();
        }
        Err(format!(
            "{fewest} clashes at the fewest after {ROUNDS} rounds"
        ))
    }

    /// Every clashing pair of shapes of two nets: the nets, the layer
    /// and the two shapes.
    fn clashes(
        &self,
        picks: &[Option<Pick>],
        others: &SpatialBoard,
    ) -> Vec<(usize, usize, Lay, Rect, Rect)> {
        let mut out = Vec::new();
        others.visit_clashes(self.models, picks, |i, j, l, s, o| {
            out.push((i, j, l, s, o));
        });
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::place::{Band, Row};
    use crate::rules::Rules;
    use crate::schematic::VDD;
    use crate::template::{Half, Side};

    fn clash_key(c: &(usize, usize, Lay, Rect, Rect)) -> (usize, usize, usize, [i64; 4], [i64; 4]) {
        let (i, j, l, a, b) = *c;
        (
            i,
            j,
            l as usize,
            [a.x0, a.y0, a.x1, a.y1],
            [b.x0, b.y0, b.x1, b.y1],
        )
    }

    fn ref_clashes(sp: &Models, picks: &[Option<Pick>]) -> Vec<(usize, usize, Lay, Rect, Rect)> {
        let mut board = Board::default();
        let mut out = Vec::new();
        for (i, pick) in picks.iter().enumerate() {
            let Some(p) = pick else {
                continue;
            };
            p.for_each_shape(|l, s| {
                for (j, o) in board.blockers(sp, l, i, &s) {
                    out.push((i, j, l, s, o));
                }
            });
            p.for_each_shape(|l, s| board.put(l, i, s));
        }
        out
    }

    fn ref_price(
        base: &Board,
        picks: &[Option<Pick>],
        sp: &Models,
        (l, net, r): (Lay, usize, &Rect),
        weight: &[u64],
        shapes: &Weights,
    ) -> Option<u64> {
        let mut b = base.clone();
        for (j, pick) in picks.iter().enumerate() {
            if j == net {
                continue;
            }
            if let Some(p) = pick {
                p.for_each_shape(|pl, ps| b.put(pl, j, ps));
            }
        }
        let mut total = Some(0u64);
        for (n, o) in b.blockers(sp, l, net, r) {
            let w = shapes.get(&pair(l, *r, o)).copied().unwrap_or(0);
            total = total.and_then(|c| weight.get(n).map(|j| c + j + w));
        }
        total
    }

    #[test]
    fn incremental_spatial_board_and_indexed_clashes_match_reference() {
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
        let tie_v0 = Rect::square(t.x_sd(6), t.tie_y(Row::N), r.v0_w);
        base.put(Lay::Gcut, n_nets, t.mid_cut_at(Band::Lower, 2));
        base.put(Lay::V0, 0, tie_v0);

        let tracks = t.tracks();
        let bx = r.m3_track_offset + 4 * r.m3_track_pitch;
        let (m3_l, m3_r) = (bx - r.m3_w / 2, bx + r.m3_w / 2);
        let pin_m3 = Rect::new(m3_l, tracks[6] - 60, m3_r, tracks[6] + 60);
        let s0 = Site::Sd(Band::Lower, Row::N, 1);
        let s1 = Site::Gate(Band::Lower, 2, Half::Whole);
        let s2 = Site::Sd(Band::Lower, Row::N, 2);
        let s3 = Site::Gate(Band::Upper, 3, Half::P);
        let p0 = Pick {
            accesses: vec![(s0, Side::Left, t.access(s0, Side::Left, tracks[2]))],
            segments: vec![t.track_segment(tracks[2], &[100, 900])],
            bridges: vec![Bridge {
                m3: Rect::new(m3_l, tracks[2] - 40, m3_r, tracks[6] + 40),
                v2: vec![
                    Rect::square(bx, tracks[2], r.v2_w),
                    Rect::square(bx, tracks[6], r.v2_w),
                ],
            }],
            pin: vec![(Lay::M3, pin_m3)],
        };
        let p1 = Pick {
            accesses: vec![(s1, Side::Left, t.access(s1, Side::Left, tracks[2]))],
            segments: vec![t.track_segment(tracks[2], &[200, 800])],
            bridges: vec![Bridge {
                m3: Rect::new(m3_l, tracks[2] - 30, m3_r, tracks[5] + 30),
                v2: vec![
                    Rect::square(bx, tracks[2], r.v2_w),
                    Rect::square(bx, tracks[5], r.v2_w),
                ],
            }],
            pin: Vec::new(),
        };
        let p2 = Pick {
            accesses: vec![(s2, Side::Left, t.access(s2, Side::Left, tracks[3]))],
            segments: vec![t.track_segment(tracks[3], &[150, 750])],
            bridges: Vec::new(),
            pin: Vec::new(),
        };
        let p3 = Pick {
            accesses: vec![(s3, Side::Right, t.access(s3, Side::Right, tracks[14]))],
            segments: vec![t.track_segment(tracks[14], &[300, 900])],
            bridges: Vec::new(),
            pin: Vec::new(),
        };
        let p1_next = Pick {
            accesses: vec![(s1, Side::Right, t.access(s1, Side::Right, tracks[4]))],
            segments: vec![t.track_segment(tracks[4], &[250, 950])],
            bridges: Vec::new(),
            pin: Vec::new(),
        };
        let p2_next = Pick {
            accesses: vec![(s2, Side::Left, t.access(s2, Side::Left, tracks[2]))],
            segments: vec![t.track_segment(tracks[2], &[150, 850])],
            bridges: vec![Bridge {
                m3: Rect::new(m3_l, tracks[2] - 30, m3_r, tracks[6] + 30),
                v2: vec![
                    Rect::square(bx, tracks[2], r.v2_w),
                    Rect::square(bx, tracks[6], r.v2_w),
                ],
            }],
            pin: Vec::new(),
        };

        let nets = [
            ("n0".to_string(), vec![s0]),
            ("n1".to_string(), vec![s1]),
            ("n2".to_string(), vec![s2]),
            ("n3".to_string(), vec![s3]),
        ];
        let ports = [true, false, false, false];
        let neg = Negotiation {
            t: &t,
            models: &sp,
            nets: &nets,
            ports: &ports,
            base: &base,
        };
        let weight = [2u64, 5, 7, 11];
        let mut pair_w = Weights::default();
        pair_w.insert(pair(Lay::M2, p0.segments[0], p1.segments[0]), 19);

        let probes = [
            (Lay::M2, p0.segments[0]),
            (Lay::M2, p1.segments[0]),
            (Lay::M2, p1_next.segments[0]),
            (Lay::M3, p0.bridges[0].m3),
            (Lay::V2, Rect::square(bx, tracks[2], r.v2_w)),
            (Lay::V0, tie_v0),
            (Lay::M1, t.rail(0, 120)),
        ];

        let mut others = SpatialBoard::new(&base, n_nets);
        let mut picks: Vec<Option<Pick>> = vec![None; n_nets];
        let updates = [
            (0usize, p0),
            (1, p1),
            (2, p2),
            (3, p3),
            (1, p1_next),
            (2, p2_next),
        ];
        for (net_idx, pick) in updates {
            others.set_pick(net_idx, &pick);
            picks[net_idx] = Some(pick);
            let mut got = neg.clashes(&picks, &others);
            let mut want = ref_clashes(&sp, &picks);
            got.sort_by_key(clash_key);
            want.sort_by_key(clash_key);
            assert_eq!(got, want, "clashes after updating net {net_idx}");
            for net in 0..n_nets {
                for &(l, rect) in &probes {
                    let want_p = ref_price(&base, &picks, &sp, (l, net, &rect), &weight, &pair_w);
                    let got_p = others.price_against(&sp, l, net, &rect, &weight, &pair_w);
                    assert_eq!(got_p, want_p, "update {net_idx} net {net} {l:?}");
                }
            }
        }
        let final_clashes = neg.clashes(&picks, &others);
        assert!(!final_clashes.is_empty());
    }
}
