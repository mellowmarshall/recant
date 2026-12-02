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

use std::collections::{BTreeMap, HashMap};

use crate::negotiate_net::{NetRoute, Pick, Weights, pair};
use crate::route::{Access, Bridge};
use crate::search::{Board, Lay, Models};
use crate::shapes::Rect;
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
        let mut history = History::default();
        let mut picks: Vec<Option<Pick>> = vec![None; n];
        let (mut fewest, mut since) = (usize::MAX, 0);
        let mut moving: Vec<usize> = (0..n).collect();
        for round in 0..ROUNDS {
            for &i in &moving {
                let mut others = self.base.clone();
                for (j, p) in picks.iter().enumerate() {
                    for (l, s) in p.iter().filter(|_| j != i).flat_map(Pick::shapes) {
                        others.put(l, j, s);
                    }
                }
                let (sites, h) = (&self.nets[i].1, (&history.board, &history.weight[..]));
                let w = (&weight[i][..], &shapes);
                let me = (i, self.ports[i]);
                let mut net = NetRoute::new(self.t, self.models, me, sites, &others, w, h);
                let p = net.route();
                *tries += net.tries;
                let (_, p) =
                    p.ok_or_else(|| format!("{}: no routing clear of the rails", self.nets[i].0))?;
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
        }
        Err(format!(
            "{fewest} clashes at the fewest after {ROUNDS} rounds"
        ))
    }

    /// Every clashing pair of shapes of two nets: the nets, the layer
    /// and the two shapes.
    fn clashes(&self, picks: &[Option<Pick>]) -> Vec<(usize, usize, Lay, Rect, Rect)> {
        let mut board = Board::default();
        let mut out = Vec::new();
        for (i, p) in picks.iter().enumerate() {
            let shapes = p.as_ref().map(Pick::shapes).unwrap_or_default();
            for (l, s) in &shapes {
                let on = board.blockers(self.models, *l, i, s);
                out.extend(on.into_iter().map(|(j, o)| (i, j, *l, *s, o)));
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
}

/// The places nets have clashed: each shape of a clash, kept once, and
/// the rounds it clashed in, its cost to any net's shape near it.
#[derive(Default)]
struct History {
    board: Board,
    weight: Vec<u64>,
    at: HashMap<(Lay, Rect), usize>,
}

impl History {
    /// One more clash of shape `s` on `l` among `n` nets: the shapes'
    /// indices are past the nets' and the rails'.
    fn add(&mut self, n: usize, l: Lay, s: Rect) {
        if self.weight.is_empty() {
            self.weight = vec![0; n + 2];
        }
        let k = *self.at.entry((l, s)).or_insert_with(|| {
            self.board.put(l, self.weight.len(), s);
            self.weight.push(0);
            self.weight.len() - 1
        });
        self.weight[k] += 1;
    }
}
