//! The positive control of `#142`'s block `G` (issue #502).
//!
//! The block `G` reads the 8-phase block's own kept energy on even-harmonic
//! clocks (`Shape::Evens`). On #494's `1 MHz` vectors the block's
//! `Δkept/D` is `−0.001 .. +0.004` points of `D`, while the cell
//! `Error::Evens` bench's delivered share rises by `+0.29 .. +0.55` points.
//! The control drives the block with even vectors that a bench prices,
//! scaled so the bench's price is well above the block's resolution, and
//! asks whether the block's `Δkept/D` follows the price.
//!
//! - **The price** of an 8-rail vector set on a bench: the net delivered
//!   share of the rotated 3-clock rises ([`predicted`], the share
//!   `Σ_a (D_a / D) rise_a` without the clamp at 0). For one vector on
//!   all 8 rails it is that vector's own rise.
//! - **The rule** (set before the control runs): a pair is resolved when
//!   the price is at least [`FLOOR`]; a resolved pair agrees when the
//!   block has the price's sign and is within [`RATIO`] of it. The block
//!   moves when its largest `|Δkept/D|` is at least [`FLOOR`]. A bench
//!   predicts the block when the block moves, at least one pair is
//!   resolved, and every resolved pair agrees ([`Verdict::predicts`]).
//!
//! **At `10 MHz`** (issue #506, `tests/bank_block_control_ten.rs`: #494's
//! directional case, `φ2` SPICE and 7 rails from the model): the block
//! moves (`+0.012 .. +0.424` points on `φ2`'s vector at `×1 .. ×16`,
//! monotonic); neither bench predicts it (`LVT 0.70 V`: `0` of `6`
//! resolved pairs agree, `SRAM 0.70 V`: `0` of `5`); #494's `LVT` `G`
//! kinds are lower bounds of the block `G` on all `8` measured sets, the
//! `SRAM` kinds are not.

use crate::bank_trap_g::GBase;
use crate::bank_trap_rails::delivered_share;
use crate::clocks::TICKS;
use crate::harmonic::Even;

/// The smallest price (and block move) the control resolves: `0.05`
/// points of `D`, `10×` the block's largest `|Δkept/D|` on #494's sets.
pub const FLOOR: f64 = 5e-4;

/// The band of the block's `Δkept/D` over the price that agrees.
pub const RATIO: (f64, f64) = (0.5, 2.0);

/// The scales of the control vectors.
pub const SCALES: [f64; 4] = [1.0, 4.0, 8.0, 16.0];

/// The vector `e` times `s` on all 8 rails.
pub fn uniform(e: Even, s: f64) -> [Even; TICKS] {
    [e.scale(s); TICKS]
}

/// Every rail's vector of `es` times `s`.
pub fn scaled(es: &[Even; TICKS], s: f64) -> [Even; TICKS] {
    es.map(|e| e.scale(s))
}

/// The block's kept-energy rise over the base block, a fraction of the
/// base block's delivered energy `del0` (the block `G`'s `Δkept/D`).
pub fn block_rise(kept: f64, kept0: f64, del0: f64) -> f64 {
    (kept - kept0) / del0
}

/// A bench's price of a vector set: the net delivered share of the
/// rotated 3-clock rises `evens` (one per activation rail) with the
/// block's rail energies `delivered`.
pub fn predicted(evens: &[f64; TICKS], delivered: &[f64; TICKS]) -> f64 {
    delivered_share(evens, delivered).0
}

/// A resolution: the largest `|x|` of `xs` (measures whose true value is
/// about 0).
pub fn resolution(xs: &[f64]) -> f64 {
    xs.iter().fold(0.0, |a, x| a.max(x.abs()))
}

/// A bench `G` with the delivered energy `del` (J per cycle): the rise
/// `rise` (of `ΔE/D`, a rise below 0 counted as 0) charged on the base
/// block's kept energy, `kept0 + rise·del0`, and `del` as the delivered
/// energy. With `del = del0` it is [`GBase::of_rise`]; with the block's
/// own delivered energy it uses the same delivered term as the block `G`.
pub fn of_rise_at(g: &GBase, rise: f64, del: f64, extra: f64) -> [[f64; 2]; 2] {
    g.g(g.kept0 + rise.max(0.0) * g.del0, del, extra)
}

/// Whether the `G` spans `bound` are a lower bound of `block` on one set:
/// at both drivers the bound's low end is not above the block's.
pub fn holds(bound: [[f64; 2]; 2], block: [[f64; 2]; 2]) -> bool {
    (0..2).all(|d| bound[d][0] <= block[d][0])
}

/// One control vector set: the block's `Δkept/D` and a bench's price.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pair {
    /// The block's `Δkept/D`.
    pub block: f64,
    /// The bench's price.
    pub price: f64,
}

impl Pair {
    /// `None` when the price is below [`FLOOR`] (unresolved), else whether
    /// the block has its sign and is within [`RATIO`] of it.
    pub fn agrees(&self) -> Option<bool> {
        if self.price.abs() < FLOOR {
            return None;
        }
        let r = self.block / self.price;
        Some(r >= RATIO.0 && r <= RATIO.1)
    }
}

/// The control's result for one bench.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Verdict {
    /// The block's largest `|Δkept/D|` reached [`FLOOR`].
    pub moves: bool,
    /// Pairs with a price of at least [`FLOOR`].
    pub resolved: usize,
    /// Resolved pairs that agree.
    pub agree: usize,
}

impl Verdict {
    /// The verdict of `pairs`.
    pub fn of(pairs: &[Pair]) -> Self {
        let moves = pairs.iter().any(|p| p.block.abs() >= FLOOR);
        let got: Vec<bool> = pairs.iter().filter_map(Pair::agrees).collect();
        Verdict {
            moves,
            resolved: got.len(),
            agree: got.iter().filter(|a| **a).count(),
        }
    }

    /// Whether the bench predicts the block: the block moves, a pair is
    /// resolved and every resolved pair agrees.
    pub fn predicts(&self) -> bool {
        self.moves && self.resolved > 0 && self.agree == self.resolved
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const E: Even = Even {
        amp: [2e-3, 1e-3, 5e-4],
        phase: [0.1, 0.2, 0.3],
    };

    #[test]
    fn the_control_vectors_scale_every_amplitude_and_keep_the_phases() {
        let u = uniform(E, 4.0);
        assert!(
            u.iter()
                .all(|e| e.amp == [8e-3, 4e-3, 2e-3] && e.phase == E.phase)
        );
        let mut es = [E; TICKS];
        es[3] = E.scale(0.5);
        let s = scaled(&es, 16.0);
        assert_eq!(s[3].amp, [16e-3, 8e-3, 4e-3]);
        assert_eq!(s[0].amp, [32e-3, 16e-3, 8e-3]);
        assert_eq!(SCALES, [1.0, 4.0, 8.0, 16.0]);
    }

    #[test]
    fn a_bound_holds_only_at_or_below_the_block_at_both_drivers() {
        let block = [[0.96, 0.97], [0.95, 0.96]];
        assert!(holds(block, block));
        assert!(holds([[0.90, 0.99], [0.94, 0.99]], block));
        // near misses: one driver's low end above the block's
        assert!(!holds([[0.9601, 0.97], [0.90, 0.96]], block));
        assert!(!holds([[0.90, 0.97], [0.9501, 0.96]], block));
    }

    #[test]
    fn a_bench_g_at_the_blocks_delivered_energy_charges_that_energy() {
        let g = GBase {
            base: [[1.0, 1.0], [1.0, 1.0]],
            eta: [[0.97, 0.98], [0.98, 0.99]],
            kept0: 0.1,
            del0: 10.0,
            ct_v2: 1000.0,
        };
        assert_eq!(of_rise_at(&g, 0.01, 10.0, 0.0), g.of_rise(0.01, 0.0));
        assert_eq!(of_rise_at(&g, -0.5, 10.0, 0.0), g.of_rise(0.0, 0.0));
        // kept 0.1 + 0.01 × 10 = 0.2 on D = 20: loss 0.2 + 0.03 × 20 = 0.8
        let at = of_rise_at(&g, 0.01, 20.0, 0.0);
        assert!((at[0][0] - 1.25).abs() < 1e-12, "{at:?}");
    }

    #[test]
    fn the_resolution_is_the_largest_magnitude() {
        assert_eq!(resolution(&[1e-4, -3e-4, 2e-4]), 3e-4);
        assert_eq!(resolution(&[]), 0.0);
    }

    #[test]
    fn the_block_rise_is_over_the_base_blocks_delivered_energy() {
        assert!((block_rise(0.36, 0.35, 10.0) - 1e-3).abs() < 1e-15);
        assert!(block_rise(0.34, 0.35, 10.0) < 0.0);
    }

    #[test]
    fn the_price_is_the_net_share_not_the_clamped_one() {
        let mut ev = [0.0; TICKS];
        ev[2] = 0.01;
        ev[5] = -0.01;
        let mut del = [1.0; TICKS];
        del[2] = 3.0;
        // net: (0.03 − 0.01) / 10 = 0.002; clamped would be 0.003
        assert!((predicted(&ev, &del) - 0.002).abs() < 1e-15);
        assert!((predicted(&[0.004; TICKS], &[2.0; TICKS]) - 0.004).abs() < 1e-15);
    }

    #[test]
    fn a_pair_agrees_inside_the_band_and_not_outside_or_on_the_other_sign() {
        let p = |block, price| Pair { block, price }.agrees();
        assert_eq!(p(1e-3, 4e-4), None);
        assert_eq!(p(1e-3, 1e-3), Some(true));
        // near misses at both band ends
        assert_eq!(p(0.5, 1.0), Some(true));
        assert_eq!(p(2.0, 1.0), Some(true));
        assert_eq!(p(0.51e-3, 1e-3), Some(true));
        assert_eq!(p(0.49e-3, 1e-3), Some(false));
        assert_eq!(p(1.99e-3, 1e-3), Some(true));
        assert_eq!(p(2.01e-3, 1e-3), Some(false));
        assert_eq!(p(-1e-3, 1e-3), Some(false));
        assert_eq!(p(-1e-3, -1e-3), Some(true));
        assert_eq!(p(0.0, FLOOR), Some(false));
    }

    #[test]
    fn a_bench_predicts_the_block_only_when_the_block_moves_and_every_pair_agrees() {
        let ok = [
            Pair {
                block: 6e-4,
                price: 1e-4,
            },
            Pair {
                block: 2e-3,
                price: 1.5e-3,
            },
        ];
        let v = Verdict::of(&ok);
        assert_eq!((v.moves, v.resolved, v.agree), (true, 1, 1));
        assert!(v.predicts());
        // a resolved pair off the band
        let bad = [
            ok[0],
            Pair {
                block: 2e-4,
                price: 1.5e-3,
            },
        ];
        assert!(!Verdict::of(&bad).predicts());
        // nothing resolved: no prediction
        let none = [Pair {
            block: 6e-4,
            price: 1e-4,
        }];
        assert!(!Verdict::of(&none).predicts());
        // the block does not move: no prediction, even with no resolved pair failing
        let still = [Pair {
            block: 4.9e-4,
            price: 4e-4,
        }];
        assert!(!Verdict::of(&still).moves);
        let at = [Pair {
            block: FLOOR,
            price: 1e-4,
        }];
        assert!(Verdict::of(&at).moves);
    }
}
