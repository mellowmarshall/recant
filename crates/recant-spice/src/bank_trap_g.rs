//! `#142`'s block `G` of a trapped 8-rail bank from each rail's own cost,
//! from the costliest rail, from the cell `Error::Evens` bench and from the
//! 8-phase block, one construction for every pick (issues #486, #491, #494).
//!
//! `G = E_CMOS / loss`, `loss = kept + (1 − η') D` ([`loss_per_op`]) with
//! `η' = η − Δloss / (C_T V_dd²)`: `η` the trapped coupled deck's at the
//! two drivers, `Δloss` the 8-rail extra trap loss per cycle (switched
//! traps less the `0 ppm` ideal traps) [I: linear superposition]. Each
//! `G` is a span over `η`'s range (low, high), one per driver case.
//!
//! - **Own rail `a`** [I]: the block keeps `kept0 + max(rise_a, 0) D`, with
//!   `rise_a` the single-rail cell bench (`Error::Even`) rise of `ΔE/D` on
//!   rail `a` (a fraction of the delivered energy, the bench's unit).
//! - **Costliest rail** [I]: the own-rail `G` of the rail with the largest
//!   rise, the lowest of the 8 (the single-rail bound).
//! - **Cell `Error::Evens`** [I]: the 3-clock bench rises, rotated to each
//!   activation rail, weighted by each rail's delivered share
//!   ([`delivered_share`], clamped at 0).
//! - **Block**: the 8-phase block's own kept and delivered energy.
//!
//! #486's check: the block `G` is not below the single-rail bound by more
//! than [`BOUND_SLACK`].

use crate::bank_margin::{Error, Point, rise};
use crate::bank_slow_cost::loss_per_op;
use crate::bank_trap_rails::{costliest, delivered_share, rot_evens};
use crate::clocks::TICKS;
use crate::harmonic::Even;

/// The slack of #486's "block `G` not below the single-rail bound" check.
pub const BOUND_SLACK: f64 = 1e-3;

/// The common terms of one pick's `G`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GBase {
    /// The untrapped bank's loss per operation at the two drivers, J
    /// (`E_CMOS`'s stand-in: `G` is the ratio).
    pub base: [[f64; 2]; 2],
    /// The trapped coupled deck's `η` range `[low, high]` at the two
    /// drivers (`Each`, `Shared`).
    pub eta: [[f64; 2]; 2],
    /// The base block's kept energy per cycle, J.
    pub kept0: f64,
    /// The base block's delivered energy per cycle, J.
    pub del0: f64,
    /// `C_T V_dd²` over the 8 rails, J.
    pub ct_v2: f64,
}

/// One driver's `G` span `[low, high]` over `η`'s range.
pub fn g_span(
    base: [f64; 2],
    eta: [f64; 2],
    kept: f64,
    del: f64,
    extra: f64,
    ct_v2: f64,
) -> [f64; 2] {
    let l = loss_per_op(kept, del, eta.map(|e| e - extra / ct_v2));
    let (a, b) = (base[0] / l[0], base[1] / l[1]);
    [a.min(b), a.max(b)]
}

impl GBase {
    /// Both drivers' `G` spans (`[Each, Shared]`) at `kept` and `del` with
    /// the extra trap loss `extra` (J per cycle).
    pub fn g(&self, kept: f64, del: f64, extra: f64) -> [[f64; 2]; 2] {
        [0, 1].map(|d| g_span(self.base[d], self.eta[d], kept, del, extra, self.ct_v2))
    }

    /// The `G` of a bench rise `rise` (of `ΔE/D`) charged on the base
    /// block, a rise below zero counted as zero.
    pub fn of_rise(&self, rise: f64, extra: f64) -> [[f64; 2]; 2] {
        self.g(self.kept0 + rise.max(0.0) * self.del0, self.del0, extra)
    }
}

/// Every `G` of one 8-rail even vector set.
#[derive(Debug, Clone, PartialEq)]
pub struct RailGs {
    /// Per rail, the own-rail `G` (`[Each, Shared]` spans).
    pub own: [[[f64; 2]; 2]; TICKS],
    /// The costliest rail and its `G` (the single-rail bound).
    pub costliest: (usize, [[f64; 2]; 2]),
    /// The cell `Error::Evens` `G`.
    pub cell: [[f64; 2]; 2],
    /// The block's `G`.
    pub block: [[f64; 2]; 2],
}

impl RailGs {
    /// From the single-rail rises `single` and the rotated 3-clock rises
    /// `evens` (each a rise of `ΔE/D`), the rails' delivered
    /// energy `delivered` (J), the block's delivered and kept energy per
    /// cycle (J, [`crate::bank_trap_rails::block_energy`]'s order) and the
    /// extra trap loss `extra` (J per cycle).
    pub fn new(
        g: &GBase,
        single: &[f64; TICKS],
        evens: &[f64; TICKS],
        delivered: &[f64; TICKS],
        (del_b, kept_b): (f64, f64),
        extra: f64,
    ) -> Self {
        let own = single.map(|r| g.of_rise(r, extra));
        let (worst, rise) = costliest(single);
        Self {
            own,
            costliest: (worst, g.of_rise(rise, extra)),
            cell: g.of_rise(delivered_share(evens, delivered).1, extra),
            block: g.g(kept_b, del_b, extra),
        }
    }

    /// #486's check: whether the block `G`'s low end at either driver is
    /// below the single-rail bound's by more than [`BOUND_SLACK`].
    pub fn block_below_bound(&self) -> bool {
        (0..2).any(|d| self.block[d][0] < self.costliest.1[d][0] - BOUND_SLACK)
    }
}

/// The largest of `rises` over `two` (the even budget's unit: the 3rd's
/// 2° cost), and the rail where it is.
pub fn worst_budget(rises: &[f64; TICKS], two: f64) -> (usize, f64) {
    let (a, r) = costliest(rises);
    (a, r / two)
}

/// The cell bench runs of the 8-rail vector set `es` at `ramp`: each
/// rail alone (`Error::Even`) and each rotation of the 3-clock vectors
/// (`Error::Evens`).
pub fn bench_jobs(ramp: f64, es: &[Even; TICKS]) -> Vec<(f64, Option<Error>)> {
    (0..TICKS)
        .flat_map(|a| {
            [
                (ramp, Some(Error::Even(es[a]))),
                (ramp, Some(Error::Evens(rot_evens(es, a)))),
            ]
        })
        .collect()
}

/// Per rail, the single-rail and the rotated 3-clock rises of `ΔE/D` of
/// `es` at `ramp` from the bench points `pts` (`None` if a run is missing).
pub fn rises(pts: &[Point], ramp: f64, es: &[Even; TICKS]) -> Option<[[f64; TICKS]; 2]> {
    let mut out = [[0.0; TICKS]; 2];
    for a in 0..TICKS {
        out[0][a] = rise(pts, ramp, Error::Even(es[a]))?;
        out[1][a] = rise(pts, ramp, Error::Evens(rot_evens(es, a)))?;
    }
    Some(out)
}

/// Per rail, the rotated 3-clock rise of `ΔE/D` of `es` at `ramp` from
/// the bench points `pts` (`None` if a run is missing).
pub fn rises_evens(pts: &[Point], ramp: f64, es: &[Even; TICKS]) -> Option<[f64; TICKS]> {
    let mut out = [0.0; TICKS];
    for (a, o) in out.iter_mut().enumerate() {
        *o = rise(pts, ramp, Error::Evens(rot_evens(es, a)))?;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> GBase {
        GBase {
            base: [[1.0, 1.0], [1.0, 1.0]],
            eta: [[0.97, 0.98], [0.98, 0.99]],
            kept0: 0.1,
            del0: 10.0,
            ct_v2: 1000.0,
        }
    }

    #[test]
    fn the_span_is_low_then_high_over_eta() {
        // loss = 0.1 + 0.03 × 10 = 0.4 and 0.1 + 0.02 × 10 = 0.3
        let s = g_span([0.4, 0.3], [0.97, 0.98], 0.1, 10.0, 0.0, 1000.0);
        assert!((s[0] - 1.0).abs() < 1e-12 && (s[1] - 1.0).abs() < 1e-12);
        let s = g_span([0.36, 0.36], [0.97, 0.98], 0.1, 10.0, 0.0, 1000.0);
        assert!((s[0] - 0.9).abs() < 1e-12 && (s[1] - 1.2).abs() < 1e-12);
        // an extra trap loss lowers η' and G
        let x = g_span([0.36, 0.36], [0.97, 0.98], 0.1, 10.0, 10.0, 1000.0);
        // η' = 0.96 / 0.97: loss 0.5 / 0.4
        assert!((x[0] - 0.72).abs() < 1e-12 && (x[1] - 0.9).abs() < 1e-12);
    }

    #[test]
    fn a_negative_rise_costs_nothing_and_a_positive_one_is_charged_on_delivered() {
        let g = base();
        assert_eq!(g.of_rise(-0.5, 0.0), g.of_rise(0.0, 0.0));
        let at = g.of_rise(0.01, 0.0);
        // kept 0.1 + 0.01 × 10 = 0.2; loss 0.2 + 0.03 × 10 = 0.5 → G 2.0 at η 0.97
        assert!((at[0][0] - 2.0).abs() < 1e-12, "{at:?}");
        assert!(at[1][0] < g.of_rise(0.0, 0.0)[1][0]);
    }

    #[test]
    fn the_costliest_rail_is_the_lowest_own_rail_g() {
        let g = base();
        let single = [0.0, 0.01, 0.03, 0.02, -0.1, 0.0, 0.025, 0.0];
        let gs = RailGs::new(&g, &single, &[0.0; TICKS], &[1.0; TICKS], (10.0, 0.1), 0.0);
        assert_eq!(gs.costliest.0, 2);
        for own in &gs.own {
            assert!(own[0][0] >= gs.costliest.1[0][0] && own[1][0] >= gs.costliest.1[1][0]);
        }
        assert_eq!(gs.own[4], g.of_rise(0.0, 0.0));
        assert_eq!(gs.block, g.of_rise(0.0, 0.0));
    }

    #[test]
    fn the_cell_g_weighs_each_rails_evens_rise_by_its_delivered_share() {
        let g = base();
        let mut evens = [0.0; TICKS];
        evens[3] = 0.04;
        evens[5] = -0.04;
        let mut del = [1.0; TICKS];
        del[3] = 3.0;
        // clamped share: 0.04 × 3 / 10 = 0.012
        let gs = RailGs::new(&g, &[0.0; TICKS], &evens, &del, (10.0, 0.1), 0.0);
        let want = g.of_rise(0.012, 0.0);
        let close =
            |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).abs() < 1e-9 && (a[1] - b[1]).abs() < 1e-9;
        assert!(
            close(gs.cell[0], want[0]) && close(gs.cell[1], want[1]),
            "{:?}",
            gs.cell
        );
    }

    #[test]
    fn a_block_below_the_bound_is_caught_and_one_at_the_slack_is_not() {
        let g = base();
        let single = [0.0, 0.0, 0.02, 0.0, 0.0, 0.0, 0.0, 0.0];
        let bound = g.of_rise(0.02, 0.0);
        let ok = RailGs::new(&g, &single, &[0.0; TICKS], &[1.0; TICKS], (10.0, 0.1), 0.0);
        assert!(!ok.block_below_bound());
        // a block that keeps more than the costliest rail charges
        let bad = RailGs::new(&g, &single, &[0.0; TICKS], &[1.0; TICKS], (10.0, 0.35), 0.0);
        assert!(bad.block[0][0] < bound[0][0] - BOUND_SLACK);
        assert!(bad.block_below_bound());
        // near miss: the bound itself, less half the slack
        let mut near = ok.clone();
        near.block = bound.map(|s| [s[0] - 0.5 * BOUND_SLACK, s[1]]);
        assert!(!near.block_below_bound());
        near.block[1][0] -= BOUND_SLACK;
        assert!(near.block_below_bound());
    }

    #[test]
    fn the_worst_budget_is_the_largest_rise_over_the_two_degree_cost() {
        let r = [0.1, 0.3, 0.2, 0.0, 0.0, 0.0, 0.0, 0.25];
        assert_eq!(worst_budget(&r, 1.0), (1, 0.3));
        assert_eq!(worst_budget(&r, 2.0), (1, 0.15));
    }
}
