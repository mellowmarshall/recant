//! Issue #1537 (Refs #586) Part 2: Corner 8-phase block admissibility
//! (`Ctx::new_at`, `ramp/40`, `Pattern::Random`, `after_waves = 1`) across
//! the 4 extreme PVT corners (`SS`/`FF` × `{−40, 125 °C}`) and both picks
//! (`10 MHz SRAM 0.70 V`, `1 MHz SRAM 0.60 V`).
//!
//! For each `(pick, corner)`, runs the real 8-phase `px::chain` block on:
//! 1. `nominal` (`Bank::ideal(9)`),
//! 2. `joint_tt`: `pat(12, 8)` at `PRIMARY_JOINT_SHARE = 0.15` on frozen `TT`
//!    margins (`SRAM_070.set` / `SRAM_060.set`),
//! 3. `evens`: `#1367` scaled `FROZEN_EVEN_BUDGET` (`[0.50, 0.45]×`) vectors,
//! 4. `joint_corner`: `pat(12, 8)` at `PRIMARY_JOINT_SHARE = 0.15` on Part 1's
//!    corner-derived `Set` (runs an extra block deck only when the corner `Set`
//!    differs from frozen `TT`; otherwise reuses `joint_tt` from the store).
//!
//! `#142 G_rel` is computed via [`GBase`] against the corner's own nominal
//! `(del0, kept0)` and corner trapped coupled `η` (`bank_corner_g::PINNED_COUPLED_T_ETA`,
//! `after_waves = 0`, `ramp/40`, ideal even traps).

use std::path::Path;
use std::sync::Mutex;
use std::time::Instant;

use crate::asap7;
use crate::bank_anchor as ba;
use crate::bank_corner_g as bcg;
use crate::bank_corner_margins::{LABELS, frozen_even_vectors, joint_err};
use crate::bank_corner_margins_pins as pins;
use crate::bank_corner_real_trap::EXTREME_CORNERS;
use crate::bank_cosim::Pattern;
use crate::bank_cosim_jobs::{Block, Ctx};
use crate::bank_margin::Error;
use crate::bank_margins::{self as ms, Set};
use crate::bank_trap_g::GBase;
use crate::bank_trap_rails as rl;
use crate::ngspice_budget::{Ledger, recording};
use crate::vdd_flavor::Cond;

/// Evaluated 8-phase block waveform metrics for one corner waveform case.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BlockCaseMetrics {
    /// Chain `outcome.functional()`.
    pub functional: bool,
    /// Chain `outcome.used()` worst tolerance fraction.
    pub used: f64,
    /// 8-rail mean delivered energy per cycle, J.
    pub del_j: f64,
    /// 8-rail mean kept energy per cycle, J.
    pub kept_j: f64,
    /// Kept energy over corner nominal `del0`, points (`100 * kept / del0`).
    pub kept_pt: f64,
    /// `#142 G_rel` `[Each, Shared] × [lo, hi]` relative to corner nominal trapped loss.
    pub g_rel: [[f64; 2]; 2],
}

/// Complete Part 2 admissibility row for one `(pick, extreme_corner)`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CornerBlockRow {
    /// Pick index (`0`: `10 MHz SRAM 0.70 V`, `1`: `1 MHz SRAM 0.60 V`).
    pub pick: usize,
    /// Extreme corner index into [`EXTREME_CORNERS`].
    pub corner_idx: usize,
    /// Process and temperature corner.
    pub cond: Cond,
    /// Whether Part 1's corner margin `Set` differed from frozen `TT`.
    pub corner_set_differs: bool,
    /// Nominal `Bank::ideal(9)` 8-phase block metrics.
    pub nominal: BlockCaseMetrics,
    /// `pat(12, 8)` at `0.15×` frozen `TT` margins (`SRAM_070` / `SRAM_060`).
    pub joint_tt: BlockCaseMetrics,
    /// `pat(12, 8)` at `0.15×` Part 1 corner margins.
    pub joint_corner: BlockCaseMetrics,
    /// Scaled `#1367` `FROZEN_EVEN_BUDGET` (`[0.50, 0.45]×`) evens metrics.
    pub evens: BlockCaseMetrics,
}

/// Whether two margin sets differ on any harmonic phase (`> 1e-9°`) or amp (`> 1e-9`).
pub fn sets_differ(a: &Set, b: &Set) -> bool {
    a.iter()
        .zip(b)
        .any(|(x, y)| x.0 != y.0 || (x.1 - y.1).abs() > 1e-9 || (x.2 - y.2).abs() > 1e-9)
}

/// Build `#142 G_rel` [`GBase`] anchored to corner nominal `(del0, kept0)` and
/// corner trapped coupled `η` (`bank_corner_g::PINNED_COUPLED_T_ETA[pick][bci]`).
pub fn corner_g_base(pick: usize, corner_idx: usize, del0: f64, kept0: f64) -> GBase {
    let bci = corner_idx + 1;
    let eta = bcg::PINNED_COUPLED_T_ETA[pick][bci];
    let base = [0, 1].map(|d| [0, 1].map(|s| kept0 + (1.0 - eta[d][s]) * del0));
    GBase {
        base,
        eta,
        kept0,
        del0,
        ct_v2: bcg::PINNED_CT_V2[pick],
    }
}

fn metrics_of(blk: &Block, del0: f64, gb: &GBase) -> BlockCaseMetrics {
    let (del_j, kept_j) = rl::block_energy(blk);
    BlockCaseMetrics {
        functional: blk.outcome.functional(),
        used: blk.outcome.used(),
        del_j,
        kept_j,
        kept_pt: 100.0 * kept_j / del0,
        g_rel: gb.g(kept_j, del_j, 0.0),
    }
}

/// Run or replay Part 2 across all 4 [`EXTREME_CORNERS`] × 2 picks (`8` rows).
/// `corner_sets[pick][corner_idx]` holds Part 1's derived corner margin [`Set`].
pub fn run_corner_block_admissibility(
    root: &Path,
    corner_sets: &[[Set; 4]; 2],
    ledger: &Ledger,
    check_pins: bool,
) -> [Vec<CornerBlockRow>; 2] {
    let cosim = root.join("bank-cosim");
    std::fs::create_dir_all(&cosim).unwrap();
    let evens = [
        frozen_even_vectors(root, 0, ledger).unwrap(),
        frozen_even_vectors(root, 1, ledger).unwrap(),
    ];
    let tt_sets = [ms::SRAM_070.set, ms::SRAM_060.set];
    let tasks: Vec<(usize, usize)> = (0..EXTREME_CORNERS.len())
        .flat_map(|ci| [(0, ci), (1, ci)])
        .collect();
    let next = Mutex::new(0usize);
    let out: Mutex<Vec<Option<CornerBlockRow>>> =
        Mutex::new((0..tasks.len()).map(|_| None).collect());
    let t0 = Instant::now();

    std::thread::scope(|sc| {
        for _ in 0..3 {
            let (tasks, next, out, l, cosim, evens) =
                (&tasks, &next, &out, ledger.clone(), &cosim, &evens);
            sc.spawn(recant_meter::carry(move || {
                loop {
                    let k = {
                        let mut g = next.lock().unwrap();
                        *g += 1;
                        *g - 1
                    };
                    let Some(&(pick, ci)) = tasks.get(k) else {
                        break;
                    };
                    let cond = EXTREME_CORNERS[ci];
                    let tc0 = Instant::now();
                    let mut cx = Ctx::new_at(&asap7::tools_dir(), cosim, pick, cond).unwrap();
                    (cx.after_waves, cx.steps_per_ramp, cx.threads) = (1, None, 2);
                    let (pf, af) = ba::JOINT_256_WORST_PAT[pick];
                    let cset = corner_sets[pick][ci];
                    let differs = sets_differ(&cset, &tt_sets[pick]);
                    let t_nom = cx.timing;
                    let t_jtt = t_nom.with_shape(
                        joint_err(tt_sets[pick], ba::PRIMARY_JOINT_SHARE, pf, af).shape(),
                    );
                    let t_ev = t_nom.with_shape(Error::Evens(evens[pick]).shape());
                    let mut ts = vec![t_nom, t_jtt, t_ev];
                    if differs {
                        ts.push(
                            t_nom.with_shape(
                                joint_err(cset, ba::PRIMARY_JOINT_SHARE, pf, af).shape(),
                            ),
                        );
                    }
                    let blks = recording(&l, || cx.blocks_at(cosim, Pattern::Random, &ts)).unwrap();
                    let (del0, kept0) = rl::block_energy(&blks[0]);
                    let gb = corner_g_base(pick, ci, del0, kept0);
                    let nominal = metrics_of(&blks[0], del0, &gb);
                    let joint_tt = metrics_of(&blks[1], del0, &gb);
                    let ev_m = metrics_of(&blks[2], del0, &gb);
                    let joint_corner = if differs {
                        metrics_of(&blks[3], del0, &gb)
                    } else {
                        joint_tt
                    };
                    let row = CornerBlockRow {
                        pick,
                        corner_idx: ci,
                        cond,
                        corner_set_differs: differs,
                        nominal,
                        joint_tt,
                        joint_corner,
                        evens: ev_m,
                    };
                    eprintln!(
                        "  PART2 [{:.1}s {:.1}s] {} | {} {:>5.1}C (diff={}) | nom(ok={} u={:.4} d0={:.6e} k0={:.4}pt) | jTT(ok={} u={:.4} G_lo=[{:.6},{:.6}]) | jC(ok={} u={:.4} G_lo=[{:.6},{:.6}]) | ev(ok={} u={:.4} G_lo=[{:.6},{:.6}])",
                        tc0.elapsed().as_secs_f64(),
                        t0.elapsed().as_secs_f64(),
                        LABELS[pick],
                        cond.corner,
                        cond.temp,
                        differs,
                        nominal.functional,
                        nominal.used,
                        nominal.del_j,
                        nominal.kept_pt,
                        joint_tt.functional,
                        joint_tt.used,
                        joint_tt.g_rel[0][0],
                        joint_tt.g_rel[1][0],
                        joint_corner.functional,
                        joint_corner.used,
                        joint_corner.g_rel[0][0],
                        joint_corner.g_rel[1][0],
                        ev_m.functional,
                        ev_m.used,
                        ev_m.g_rel[0][0],
                        ev_m.g_rel[1][0],
                    );
                    out.lock().unwrap()[k] = Some(row);
                }
            }));
        }
    });

    let mut by_pick: [Vec<CornerBlockRow>; 2] = [Vec::new(), Vec::new()];
    for ((pick, _), item) in tasks.into_iter().zip(out.into_inner().unwrap()) {
        let row = item.unwrap();
        if check_pins {
            pins::assert_part2_row(&row);
        }
        by_pick[pick].push(row);
    }
    by_pick
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corner_g_base_is_unity_at_nominal_and_monotonic_in_kept() {
        for pick in 0..2 {
            for ci in 0..EXTREME_CORNERS.len() {
                let [del0, k0_pt] = bcg::PINNED_COUPLED_BLOCK[pick][ci + 1];
                let k0 = k0_pt * 1e-2 * del0;
                let gb = corner_g_base(pick, ci, del0, k0);
                let g0 = gb.g(k0, del0, 0.0);
                let g1 = gb.g(k0 + 0.01 * del0, del0, 0.0);
                for d in 0..2 {
                    for s in 0..2 {
                        assert!((g0[d][s] - 1.0).abs() < 1e-12);
                        assert!(g1[d][s] < 1.0);
                    }
                }
            }
        }
        assert!(!sets_differ(&ms::SRAM_070.set, &ms::SRAM_070.set));
        assert!(sets_differ(&ms::SRAM_070.set, &ms::SRAM_060.set));
    }
}
