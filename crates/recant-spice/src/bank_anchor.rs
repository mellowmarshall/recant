//! Goal 1 of issue #524: measuring both budget users' needs on the
//! picks' devices (`SRAM 0.70 V` at `10 MHz`, `SRAM 0.60 V` at `1 MHz`)
//! and 8-phase block `G` per harmonic error (`px::chain`, steady window
//! `after_waves = 1`, one pattern `Random`, `ramp/40`, `< 3` seeds; block
//! step not yet resolved, see Goal 5), which established the owner-adopted
//! split (`SPLIT_ANCHOR`).
//!
//! **Owner-adopted Split & Anchor (`SPLIT_ANCHOR`, frozen in #524 commit `6fb328f`,
//! adopted on `#586` / `#295` / `#1` in #663; code devices `SRAM_070.even = 0.50`
//! and `SRAM_060.even = 0.45`, and `GUARDED_070` / `GUARDED_060` promoted into
//! [`crate::bank_settle`]):**
//! 1. **Anchor & margin unit:** Anchor on the pick's own steady `SRAM`
//!    device (`SRAM_070` 2° cost = `0.0389 pt`, `SRAM_060` 2° cost =
//!    `0.0766 pt`, `tick/3200`) paired with `#142`'s 8-phase block `G`
//!    admissibility (`outcome.functional() == true` and block-`G` drop
//!    `<= 5.0%` on `Random`, `ramp/40`). Reject `LVT`-anchored `READING_D`:
//!    at `1 MHz`, `k=3 +9.0°` breaks 8-phase block logic (`ok = false`,
//!    `-43.7%` low / `-43.5%` high `G`), and `D 0.15 pat(3,9)` drops `G`
//!    by `16.6%` (`10 MHz`: `-8.2%` Each, `-8.4%` Shared).
//! 2. **Demand-driven even allocation:** With `copies 0,2,4,6` phase
//!    rotation (`<= 0` pt: `-0.2543×` at `10 MHz`, `-0.2355×` at `1 MHz`),
//!    data balance spends `0` even budget; trap trim (`#486` 12 sets at
//!    `10 MHz`, `#494` 4 sets at `1 MHz`) sets the even demand:
//!    `FROZEN_EVEN_BUDGET = [0.50, 0.45]`× own 2° cost (covers `#486`'s
//!    `0.4977×` and `#494`'s `0.4436×`). Direct 8-phase block measurement
//!    (`#1367`, `tests/spice/bank_anchor_block_586.rs`, `after_waves = 1`,
//!    `ramp/40`, `Random` and `Seeded(1..=3)`, `#486` `Code(255)` / `#494`
//!    `Code(169)` scaled by [`FROZEN_EVEN_SCALE`] to `0.5011×` / `0.4506×`
//!    on steady `SRAM` `tick/3200`) confirms `functional() == true` on all
//!    runs and max block-`G_rel` drop `0.302%` (`10 MHz`, `Each >= 0.996980`,
//!    `Shared >= 0.998009`) and `0.470%` (`1 MHz`, `Each >= 0.995296`,
//!    `Shared >= 0.996140`), strictly within the `<= 1.0%` criterion.
//! 3. **Odd joint share & Goal 4 pre-registered pass criteria:**
//!    - Under block-`G` admissibility (`<= 5%` combined drop on 2 of 256
//!      joint patterns, `pat(0,0)` and bench-worst `pat(3,9)`, `Random`,
//!      `ramp/40`; note `1 MHz k=3 ±2°` own unit error alone drops block
//!      `G_rel` by `-6.2%..-7.4%`), `PRIMARY_JOINT_SHARE = 0.15` on
//!      `SRAM_070` / `SRAM_060` (`-1.4%` / `-2.7%` block `G`) spends
//!      `0.7279 + 0.50 = 1.228×` (`10 MHz`) and `0.6072 + 0.45 = 1.057×`
//!      (`1 MHz`) of the own `2°` unit, with pass criterion `>= 12/15`
//!      unseen ngspice runs (`seeds >= 15`) keeping `1024/1024` within
//!      `0.15` and `longest_out <= 100` cycles.
//!    - Under the strict `1.0×` own 2° sum (`worst(s) + even_need <= 1.0`),
//!      the continuous split shares are `STRICT_OWN_SHARE = [0.114, 0.140]`
//!      (linearly interpolated from [`JOINT_CURVE_WORST`], audited
//!      alongside `0.15` on the same unseen verification runs).
//! 4. **Converged 3-seed `RAIL_SEARCHED_070/060` block judge (`#1367`):**
//!    At converged `ramp/320` across `Seeded(1..=3)` (`after_waves = 1`,
//!    [`RAIL_SEARCHED_BLOCK_320`]), `RAIL_SEARCHED_070/060` lowers kept
//!    energy by `-0.0358 pt` (`-0.0360..-0.0355 pt`, `10 MHz`) and
//!    `-0.0334 pt` (`-0.0336..-0.0331 pt`, `1 MHz`) while raising coupled
//!    `G_rel` (`Each >= 1.008680` / `1.007471`, `Shared >= 1.022989` /
//!    `1.009790`). The gain exceeds both the paired 3-seed spread (`0.0005` /
//!    `0.0004 pt`) and nominal 3-seed spread (`0.0258` / `0.0246 pt`), but
//!    shrinks `17–22%` vs `ramp/40` and sits below the `0.05 pt`
//!    ([`crate::bank_block_control::FLOOR`]) adoption floor (with no corner,
//!    trap, or slow-loop validation), so `Bank::ideal(9)` remains the code
//!    reference (`RAIL_SEARCHED_*` is not adopted).

use crate::bank::Design;
use crate::bank_cosim as bc;
use crate::bank_lock::{AMP_MARGIN, PHASE_MARGIN_DEG, WAVE_MARGIN};
use crate::bank_margins::{self as ms, Device, Set};
use crate::bank_slow_run::Cycle;

pub use crate::bank_settle::{GUARDED_060, GUARDED_070, WEIGHTS_060, WEIGHTS_070};

/// Frozen Goal 1 even-user budget allocation (× own 2° cost): `[10 MHz, 1 MHz]`.
pub const FROZEN_EVEN_BUDGET: [f64; 2] = [0.50, 0.45];

/// Pre-registered maximum block-`G_rel` drop at [`FROZEN_EVEN_BUDGET`] (`1.0%`: `G_rel >= 0.99`).
pub const EVEN_BLOCK_G_DROP_MAX: f64 = 0.01;

/// Scale factors on `#486` (`Code(255)`) and `#494` (`Code(169)`) 8-rail model even vectors
/// placing worst-phase (`φ2`) steady `SRAM` `Error::Evens` cost at [`FROZEN_EVEN_BUDGET`]:
/// `[10 MHz, 1 MHz]`.
pub const FROZEN_EVEN_SCALE: [f64; 2] = [1.0327, 1.0253];

/// Verified steady `SRAM` `tick/3200` worst-phase (`φ2`) `Error::Evens` cost (× own `2°` cost)
/// of the [`FROZEN_EVEN_SCALE`]-scaled vectors: `[10 MHz, 1 MHz]`.
pub const FROZEN_EVEN_CAL_COST_X: [f64; 2] = [0.5011, 0.4506];

/// Worst-across-patterns direct 8-phase block `G_rel` low ends `[Each_lo, Shared_lo]` at
/// [`FROZEN_EVEN_BUDGET`] (`after_waves = 1`, `ramp/40`, `Random` + `Seeded(1..=3)`):
/// `[10 MHz, 1 MHz]` (max drop `0.302%` / `0.470% <= 1.0%`).
pub const FROZEN_EVEN_BLOCK_G_REL_MIN: [[f64; 2]; 2] = [[0.996980, 0.998009], [0.995296, 0.996140]];

/// Per-pattern direct 8-phase block `G_rel` low ends `[Each_lo, Shared_lo]` at
/// [`FROZEN_EVEN_BUDGET`] (`after_waves = 1`, `ramp/40`), ordered
/// `[Random, Seeded(1), Seeded(2), Seeded(3)]`: `[10 MHz, 1 MHz]`.
pub const FROZEN_EVEN_BLOCK_G_REL: [[[f64; 2]; 4]; 2] = [
    [
        [0.996982, 0.998009],
        [0.997083, 0.998139],
        [0.996980, 0.998025],
        [0.996999, 0.998021],
    ],
    [
        [0.995329, 0.996169],
        [0.995359, 0.996201],
        [0.995296, 0.996140],
        [0.995355, 0.996192],
    ],
];

/// Converged `ramp/320` 3-seed (`Seeded(1..=3)`, `after_waves = 1`) `RAIL_SEARCHED_070/060`
/// block judge rows: `[nom_kept_pt, rs_kept_pt, dkept_pt, grel_each_lo, grel_shared_lo]`
/// per seed, `[10 MHz, 1 MHz]`. Kept-energy gain (`-0.0358 / -0.0334 pt`) exceeds the 3-seed
/// spread (`0.0258 / 0.0246 pt` nominal, `0.0005 / 0.0004 pt` paired) but sits below
/// [`crate::bank_block_control::FLOOR`] (`0.05 pt`), so `Bank::ideal(9)` remains the reference.
pub const RAIL_SEARCHED_BLOCK_320: [[[f64; 5]; 3]; 2] = [
    [
        [1.154940, 1.119457, -0.035483, 1.008680, 1.022989],
        [1.129139, 1.093289, -0.035850, 1.008839, 1.023422],
        [1.149402, 1.113421, -0.035981, 1.008833, 1.023275],
    ],
    [
        [4.203537, 4.170422, -0.033115, 1.007471, 1.009790],
        [4.187816, 4.154255, -0.033560, 1.007574, 1.009912],
        [4.178977, 4.145455, -0.033522, 1.007546, 1.009901],
    ],
];

/// Frozen Goal 1 primary odd joint share on `SRAM_070` / `SRAM_060`
/// (block-`G` admissible on `Random` `pat(3,9)`, `ramp/40`: `-1.4%` / `-2.7%` block `G`;
/// combined own-`2°` total `1.228×` / `1.057×`).
pub const PRIMARY_JOINT_SHARE: f64 = 0.15;

/// Strict `1.0×` own-2° continuous joint share leaving `FROZEN_EVEN_BUDGET` (`[10 MHz, 1 MHz]`).
pub const STRICT_OWN_SHARE: [f64; 2] = [0.114, 0.140];

/// Nominal 8-phase block kept/D0 (points, `Random`, `after_waves = 1`, `ramp/40`): `[10 MHz, 1 MHz]`.
pub const BLOCK_KEPT_PT: [f64; 2] = [1.3961, 4.4777];

/// Steady-block `k=3 ±2°` and `±2%` relative `G_rel(Each)` midpoints (`Random`, `after_waves = 1`): `[10 MHz, 1 MHz]`.
/// `[+2°, -2°, +2%, -2%]`.
pub const BLOCK_K3_G_REL: [[f64; 4]; 2] = [
    [0.9581, 0.9659, 0.9888, 1.0042],
    [0.9322, 0.9401, 0.9857, 1.0074],
];

/// Steady `cell_steady` (`tick/3200`) balance knob worst Evens rise (× own 2° cost):
/// `[none, copies 0,4, copies 0,2,4,6, balanced, balanced+copies 0,2,4,6]`, `[10 MHz, 1 MHz]`.
pub const BALANCE_STEADY_COSTS: [[f64; 5]; 2] = [
    [4.5174, 0.3393, -0.2543, 2.6869, -0.2713],
    [4.9600, 0.5330, -0.2355, 3.1870, -0.2242],
];

/// Continuous `worst(share)` over 16 sign patterns (`SRAM_070` / `SRAM_060`, `tick/3200`) at
/// `[0.10, 0.15, 0.17, 0.18, 0.19, 0.20, 0.22]`, × own 2° cost (`pat = (3, 9)`).
pub const JOINT_CURVE_SHARES: [f64; 7] = [0.10, 0.15, 0.17, 0.18, 0.19, 0.20, 0.22];
/// Measured worst pattern ratios corresponding to [`JOINT_CURVE_SHARES`] (`[10 MHz, 1 MHz]`).
pub const JOINT_CURVE_WORST: [[f64; 7]; 2] = [
    [0.4120, 0.7279, 0.8742, 0.9516, 1.0316, 1.1143, 1.2881],
    [0.3318, 0.6072, 0.7380, 0.8080, 0.8803, 0.9556, 1.1150],
];

/// Strict `1.0×` own-`2°` continuous share interpolated linearly from [`JOINT_CURVE_WORST`]
/// at remaining budget `1.0 - FROZEN_EVEN_BUDGET[pick]`, rounded to `1e-3`.
pub fn strict_share(pick: usize) -> f64 {
    let target = 1.0 - FROZEN_EVEN_BUDGET[pick];
    let w = &JOINT_CURVE_WORST[pick];
    let idx = w
        .windows(2)
        .position(|p| p[0] <= target && target <= p[1])
        .expect("in range");
    let t = (target - w[idx]) / (w[idx + 1] - w[idx]);
    let s = JOINT_CURVE_SHARES[idx] + t * (JOINT_CURVE_SHARES[idx + 1] - JOINT_CURVE_SHARES[idx]);
    (1000.0 * s).round() / 1000.0
}

/// Exact continuous share needed on cycle `y` against `set`:
/// `(band_and_1st_ok, max_share_k3_to_9, [k=3, 5, 7, 9 shares])`.
pub fn cycle_share(d: &Design, y: &Cycle, set: &Set) -> (bool, f64, [f64; 4]) {
    let errs = bc::errors(d, &y.v);
    let band_1st = y.band <= WAVE_MARGIN
        && errs
            .iter()
            .find(|x| x.0 == 1)
            .is_some_and(|x| x.1.abs() <= AMP_MARGIN && x.2.abs() <= PHASE_MARGIN_DEG);
    let mut per_h = [0.0; 4];
    for x in errs.iter().filter(|x| x.0 >= 3) {
        let (a, p) = ms::margin_in(set, x.0);
        let s = (x.1.abs() / a).max(x.2.abs() / p);
        per_h[(x.0 - 3) / 2] = s;
    }
    let max_s = per_h.iter().copied().fold(0.0, f64::max);
    (band_1st, max_s, per_h)
}

/// Summary of the last `tail_len` cycles of a run against `dev`.
#[derive(Debug, Clone, Copy)]
pub struct ShareStats {
    /// Tail cycles inspected.
    pub tail_len: usize,
    /// Cycles within `dev.joint` and band/1st.
    pub within_dev: usize,
    /// Cycles failing wave band or 1st harmonic margin.
    pub band_1st_fails: usize,
    /// Continuous joint share needed for zero exits over the tail.
    pub max_share: f64,
    /// Continuous joint share at the 99th percentile (<= 1% exits).
    pub p99_share: f64,
    /// Continuous joint share at the 95th percentile (<= 5% exits).
    pub p95_share: f64,
    /// Median continuous joint share over the tail.
    pub median_share: f64,
    /// Peak per-harmonic share `[k=3, 5, 7, 9]` over the tail.
    pub per_h_max: [f64; 4],
}

/// Compute [`ShareStats`] over the last `tail_len` cycles of `cy`.
pub fn share_stats(d: &Design, cy: &[Cycle], dev: &Device, tail_len: usize) -> ShareStats {
    let tail = &cy[cy.len().saturating_sub(tail_len)..];
    let mut shares = Vec::with_capacity(tail.len());
    let mut per_h_max = [0.0f64; 4];
    let mut band_1st_fails = 0usize;
    let mut within_dev = 0usize;
    for y in tail {
        let (ok1, sm, ph) = cycle_share(d, y, &dev.set);
        if !ok1 {
            band_1st_fails += 1;
        }
        if ok1 && sm <= dev.joint {
            within_dev += 1;
        }
        for i in 0..4 {
            per_h_max[i] = per_h_max[i].max(ph[i]);
        }
        shares.push(sm);
    }
    shares.sort_by(f64::total_cmp);
    let q = |frac: f64| -> f64 {
        let idx = ((shares.len() as f64 - 1.0) * frac).ceil() as usize;
        shares[idx.min(shares.len() - 1)]
    };
    ShareStats {
        tail_len: tail.len(),
        within_dev,
        band_1st_fails,
        max_share: *shares.last().unwrap_or(&0.0),
        p99_share: q(0.99),
        p95_share: q(0.95),
        median_share: q(0.50),
        per_h_max,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bank::{C_REF, Cx, Load, ORDER, PICKS, QModel};
    use crate::steady_margins as sm;

    fn test_design() -> Design {
        let data = Load {
            c: C_REF,
            tau: 5e-12,
        };
        let none = Load { c: 0.0, tau: 5e-12 };
        Design::new(PICKS[0], (data, none), QModel::Equal)
    }

    #[test]
    fn cycle_share_matches_joint_threshold() {
        let d = test_design();
        let dev = ms::SRAM_070;
        let mut cy = Cycle {
            v: (0..=ORDER)
                .map(|k| {
                    if k % 2 == 1 {
                        d.target(k)
                    } else {
                        Cx::default()
                    }
                })
                .collect(),
            band: 0.0,
            strobed: vec![],
        };
        let (ok, s, _) = cycle_share(&d, &cy, &dev.set);
        assert!(ok && s == 0.0);
        let m7 = ms::margin_in(&dev.set, 7);
        cy.v[7] = cy.v[7] * Cx::polar(1.0, (0.20 * m7.1).to_radians());
        let (ok, s, ph) = cycle_share(&d, &cy, &dev.set);
        assert!(ok);
        assert!((s - 0.20).abs() < 1e-6 && (ph[2] - 0.20).abs() < 1e-6);
    }

    #[test]
    fn goal1_frozen_split_covers_even_trap_and_balance() {
        let devs = [ms::SRAM_070, ms::SRAM_060];
        for i in 0..2 {
            assert_eq!(devs[i].joint, PRIMARY_JOINT_SHARE);
            assert_eq!(devs[i].even, FROZEN_EVEN_BUDGET[i]);
            assert!(sm::EVENS[i].0 < FROZEN_EVEN_BUDGET[i]);
            assert_eq!(sm::EVENS[i].1, 0);
            assert!(BALANCE_STEADY_COSTS[i][2] < 0.0);
            assert!(BALANCE_STEADY_COSTS[i][4] < 0.0);
            assert!((JOINT_CURVE_WORST[i][1] - devs[i].worst).abs() < 5e-4);
            assert!((STRICT_OWN_SHARE[i] - strict_share(i)).abs() < 1e-9);
        }
    }

    #[test]
    fn share_stats_tracks_band_failures_max_and_quantiles() {
        let d = test_design();
        let dev = ms::SRAM_070;
        let m7 = ms::margin_in(&dev.set, 7);
        let mk = |s7: f64, band: f64| {
            let mut v: Vec<Cx> = (0..=ORDER)
                .map(|k| {
                    if k % 2 == 1 {
                        d.target(k)
                    } else {
                        Cx::default()
                    }
                })
                .collect();
            v[7] = v[7] * Cx::polar(1.0, (s7 * m7.1).to_radians());
            Cycle {
                v,
                band,
                strobed: vec![],
            }
        };
        // Prepend an out-of-tail cycle with s=0.90; tail holds unsorted [0.05, 0.25, 0.0(band fail), 0.10]
        let cy = [
            mk(0.90, 0.0),
            mk(0.05, 0.0),
            mk(0.25, 0.0),
            mk(0.00, WAVE_MARGIN + 0.01),
            mk(0.10, 0.0),
        ];
        let st = share_stats(&d, &cy, &dev, 4);
        assert_eq!(st.tail_len, 4);
        assert_eq!(st.band_1st_fails, 1);
        assert_eq!(st.within_dev, 2);
        assert!((st.max_share - 0.25).abs() < 1e-6);
        assert!((st.p99_share - 0.25).abs() < 1e-6);
        assert!((st.p95_share - 0.25).abs() < 1e-6);
        assert!((st.median_share - 0.10).abs() < 1e-6);
        assert!((st.per_h_max[2] - 0.25).abs() < 1e-6);
    }
}
