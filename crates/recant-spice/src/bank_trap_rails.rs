//! The trap deck on every rail (issue #465, item 1; the deck:
//! [`crate::bank_trap_run`], the trim: [`crate::bank_trap_trim`]).
//!
//! **Why.** #453 measured two rails, φ5 and φ2. Their k = 2 residuals are
//! of about the same size (1.20 and 1.13 mV with no drift), but on #269's
//! bench φ5's costs −0.09× to −0.12× the 3rd's 2° and φ2's +0.14×: the
//! sign follows the residual's phasor angle (174° and −14° at k = 2), not
//! its size. G then took the costlier rail's vector on all 8 rails, which
//! is not a bound while 6 rails are not measured.
//!
//! **What.** Each rail's steady window ([`steady`]): the mean even
//! phasors and the cycle with the largest k = 2. Over a case's source
//! orders the vector with the largest k = 2 goes on the bench
//! ([`largest`]), as #453 did. Each rail's own bench cost gives its own G;
//! the rail with the largest cost sets the G of the bank ([`costliest`]).
//! [`own_share`] gives a second figure [I]: each rail's own cost on an
//! equal share of the block's delivered energy, a cost below zero counted
//! as zero.
//!
//! **Results** (`tests/bank_trap_rails.rs`: #453's reduced deck on each of
//! the 8 rails, the traps empty at cycle 0, 3072 cycles, the steady window
//! the last 512; no drift and −286 ppm trimmed from the reading 25 % high
//! and low, 3 source orders each; 58 new runs, φ5's 9 and φ2's 5 stored).
//! With no drift the k = 2 mean is 0.054 / 0.841 / 1.129 / 0.416 / 0.861 /
//! 1.202 / 0.303 / 0.027 mV on φ0 to φ7, its angle 97° / −8° / −14° /
//! −37° / −169° / 174° / −179° / 67°. The trim leaves about ×1.04
//! (reading high) and ×1.2 (low) of no drift on every rail, and turns the
//! angle by −27° and +25°. The rail model holds within −1.6 to +4.2 % (k = 2:
//! −0.55 to +0.87 %). On #269's bench φ1, φ2 and φ3 (angles −64° to +17°)
//! cost +0.02× to +0.17× the 3rd's 2° at the 10 MHz ramp (+0.01× to +0.19×
//! at 1 MHz), φ4, φ5 and φ6 (beyond ±120°) −0.11× to +0.01×, φ0 and φ7
//! (below 0.07 mV) within ±0.01×: every measured vector, the worst
//! k = 2 cycles included, is within the 0.34× even budget. With the
//! reading 50 % off, the rail model's means cost +0.28× at most (φ2, 1 MHz)
//! [model vectors]. φ2 is the costliest rail in every case (φ1 within
//! 0.002 points of it for the worst cycle read low), so #453's G from
//! φ2's vector on all 8 rails, ×0.89–0.92 one driver per phase and
//! ×0.87–0.89 shared with no drift (×0.88–0.92 / ×0.86–0.88 trimmed), is
//! now the costliest of the 8 measured rails; each rail's own cost on its
//! share gives ×0.93–0.95 / ×0.92–0.93 [I].
//!
//! **#474: ±50 % reading error on φ1 and φ2** (`reading_50_percent_off_on_the_costliest_rails`,
//! 3 source orders each at −286 ppm = 12 trap-deck runs). Both the steady
//! means and the worst k = 2 cycles stay within the 0.34× even budget [I]: on
//! φ1, +0.15× / +0.14× (+50 %) and +0.22× / +0.27× (−50 %) at 10 / 1 MHz;
//! on φ2, +0.23× / +0.21× (+50 %, 1.534 mV) and +0.23× / +0.29× (−50 %,
//! 1.998 mV at 27.5°; model mean +0.22× / +0.28× [model; k = 2 within −0.16
//! to +0.54 %, k = 2, 4, 6 within −1.67 to +3.50 %, trap loss −0.55 to
//! −0.41 %]). φ2 remains costlier, giving G ×0.85–0.91 (Each) and ×0.84–0.87
//! (Shared) across ±50 % [I].
//!
//! **#478: per-phase even vectors on the bench and 8-phase block**
//! (`tests/bank_trap_evens.rs`: all 72 stored trap-deck runs across `0 ppm` and
//! `−286 ppm` read `±25 %`, steady means and worst `k = 2` cycles, envelope and
//! per-seed `0..3`). Driving `#269`'s cell bench with each phase's own rail
//! (`Error::Evens(rot_evens(&es, a))`, [`rot_evens`]) keeps every phase at
//! `+0.20× .. +0.27×` of `2°` (`10` and `1 MHz`), and weighting clamped rises
//! by each rail's delivered clock energy ([`delivered_share`]) gives `G`
//! `×0.905–0.942` (`Each`) / `×0.893–0.913` (`Shared`) with no drift and
//! `×0.895–0.945` / `×0.883–0.916` trimmed `±25 %` `[I]`. Driving `#370`'s
//! actual 8-phase `px::chain` block directly on [`crate::clocks::Shape::Evens`]
//! (24 SPICE runs, no `[I]`) passes [`crate::s2lal::Outcome::functional`] on
//! every run and changes `kept / D` by `−0.008` to `+0.004` percentage points,
//! lifting `#142`'s `G` to `×0.943–0.963` (`Each`) / `×0.934–0.940` (`Shared`)
//! with no drift and `×0.942–0.963` / `×0.933–0.940` at `−286 ppm` trimmed
//! `±25 %`.

//!
//! **#506: every "within the 0.34× even budget" above is on #269's `LVT
//! 0.70 V` bench.** On the picks' own `SRAM` devices every measured set is
//! over its budget ([`crate::bank_margins`], `tests/bank_margin_rails.rs`).

use crate::bank::Cx;
use crate::bank_cosim_jobs::Block;
use crate::bank_even::EVENS;
use crate::bank_trap_cap_run::TrapCapCycle;
use crate::bank_trap_run::TrapCycle;
use crate::clocks::TICKS;
use crate::harmonic::Even;

/// #426's even budget [I], fraction of the 3rd's 2° cost on #269's bench
/// (`LVT 0.70 V`): what #383's joint budget's 0.66× leaves. It judges
/// prices on that bench only; the picks' own devices have their own
/// ([`crate::bank_margins::DEVICES`], [`within_on`]; issue #506). Issue
/// #520: those prices were measured on the old window, so they are judged
/// by the old window's budget ([`crate::steady_lvt::END_EFFECT_LVT`]), not
/// by the steady one ([`crate::bank_margins::LVT_070`]).
pub const EVEN_BUDGET: f64 = crate::steady_lvt::END_EFFECT_LVT.even;

/// A run's steady window.
#[derive(Debug, Clone, PartialEq)]
pub struct Steady {
    /// The mean even phasors (k = 2, 4, 6), V.
    pub mean: [Cx; 3],
    /// The even phasors of the cycle with the largest k = 2, V.
    pub worst: [Cx; 3],
    /// That cycle, counted from the run's start.
    pub at: usize,
    /// The largest k = 2 over the window's second half, V.
    pub late: f64,
    /// The smallest k = 2 in the window, V.
    pub low: f64,
}

/// The even phasors of cycle `y`.
fn evens(y: &TrapCycle) -> [Cx; 3] {
    EVENS.map(|k| y.v[k])
}

/// The steady window of the run `c`: its last `window` cycles.
pub fn steady(c: &[TrapCycle], window: usize) -> Steady {
    let first = c.len() - window;
    let tail = &c[first..];
    let n = tail.len() as f64;
    let mean = EVENS.map(|k| {
        tail.iter()
            .fold(Cx::default(), |a, y| a + y.v[k])
            .scale(1.0 / n)
    });
    let w = (0..tail.len())
        .max_by(|&a, &b| tail[a].v[2].abs().total_cmp(&tail[b].v[2].abs()))
        .expect("a window");
    let late = tail[window / 2..]
        .iter()
        .map(|y| y.v[2].abs())
        .fold(0.0, f64::max);
    let low = tail.iter().map(|y| y.v[2].abs()).fold(f64::MAX, f64::min);
    Steady {
        mean,
        worst: evens(&tail[w]),
        at: first + w,
        late,
        low,
    }
}

/// Of a case's vectors (one per source order), the one with the largest
/// k = 2.
pub fn largest(v: &[[Cx; 3]]) -> [Cx; 3] {
    *v.iter()
        .max_by(|a, b| a[0].abs().total_cmp(&b[0].abs()))
        .expect("a vector")
}

/// The rail with the largest rise in `rises` (one per rail): its index and
/// rise.
pub fn costliest(rises: &[f64]) -> (usize, f64) {
    rises
        .iter()
        .copied()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .expect("a rail")
}

/// Each rail's own rise on an equal share of the block's delivered energy
/// [I], a rise below zero counted as zero: the mean of the clamped rises.
pub fn own_share(rises: &[f64]) -> f64 {
    rises.iter().map(|r| r.max(0.0)).sum::<f64>() / rises.len() as f64
}

/// Rotate the 8-rail even vectors `es` (`φ0..φ7`) so a cell activated on
/// [`crate::s2lal::ACT`] sees phase `a`'s rail (`φ_a`) on its activation
/// clock and `φ_{a−1}`, `φ_{a+1}` on its neighbouring clocks (issue #478).
pub fn rot_evens(es: &[Even; TICKS], a: usize) -> [Even; TICKS] {
    std::array::from_fn(|q| es[(q + a + TICKS - crate::s2lal::ACT) % TICKS])
}

/// Weighted per-phase bench rise `Σ_a (delivered[a] / D) rises[a]` across
/// the 8 phases: `(net, clamped_nonneg)` where `clamped_nonneg` replaces
/// negative per-phase rises with `0` (issue #478).
pub fn delivered_share(rises: &[f64], delivered: &[f64]) -> (f64, f64) {
    let total: f64 = delivered.iter().sum();
    if total <= 0.0 {
        return (0.0, 0.0);
    }
    let net = rises.iter().zip(delivered).map(|(r, d)| r * d).sum::<f64>() / total;
    let clamped = rises
        .iter()
        .zip(delivered)
        .map(|(r, d)| r.max(0.0) * d)
        .sum::<f64>()
        / total;
    (net, clamped)
}

/// Whether `rise` is within [`EVEN_BUDGET`] of the 3rd's 2° cost `two`
/// (both on #269's bench, the old window).
pub fn within(rise: f64, two: f64) -> bool {
    within_on(&crate::steady_lvt::END_EFFECT_LVT, rise, two)
}

/// Whether `rise` is within device `dev`'s even budget of its 3rd's 2°
/// cost `two` (both on `dev`'s bench; issue #506).
pub fn within_on(dev: &crate::bank_margins::Device, rise: f64, two: f64) -> bool {
    rise <= dev.even * two
}

/// Delivered and kept (`delivered − recovered`) energy per cycle summed over all 8 rails of `b`, J.
pub fn block_energy(b: &Block) -> (f64, f64) {
    b.rails.iter().fold((0.0, 0.0), |a, r| {
        let n = r.len() as f64;
        let del = r.iter().map(|x| x.delivered).sum::<f64>() / n;
        let rec = r.iter().map(|x| x.recovered).sum::<f64>() / n;
        (a.0 + del, a.1 + del - rec)
    })
}

/// Mean delivered energy per cycle on each rail `0..8` of `b`, J.
pub fn rail_delivered(b: &Block) -> [f64; TICKS] {
    std::array::from_fn(|p| {
        let r = &b.rails[p];
        r.iter().map(|x| x.delivered).sum::<f64>() / r.len() as f64
    })
}

/// The spread of the k = 2 amplitude over the steady window of the run
/// `c` (its last `window` cycles), in blocks of `block` cycles: the
/// smallest and largest block mean's `|V_2|` as a fraction of the window
/// mean's, less 1. The traps ring as a damped beat (about 570 cycles at
/// 10 MHz), so a 512-cycle window spans about one beat, and this is the
/// beat's swing inside the window, not the fill's tail.
pub fn block_spread(c: &[TrapCycle], window: usize, block: usize) -> (f64, f64) {
    let tail = &c[c.len() - window..];
    let m = |h: &[TrapCycle]| {
        h.iter()
            .fold(Cx::default(), |a, y| a + y.v[2])
            .scale(1.0 / h.len() as f64)
            .abs()
    };
    let all = m(tail);
    tail.chunks(block)
        .map(|b| m(b) / all - 1.0)
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), x| {
            (lo.min(x), hi.max(x))
        })
}

/// Mean per-cycle motional loss (`J`) over the last `window` cycles of `c`.
pub fn steady_trap_loss(c: &[TrapCycle], window: usize) -> f64 {
    let tail = &c[c.len() - window..];
    tail.iter().map(|y| y.loss.iter().sum::<f64>()).sum::<f64>() / tail.len() as f64
}

/// Mean per-cycle `(motional_loss_j, switch_loss_j)` over the last `window` cycles of `c`.
pub fn steady_cap_loss(c: &[TrapCapCycle], window: usize) -> (f64, f64) {
    let tail = &c[c.len() - window..];
    let n = tail.len() as f64;
    let mot = tail.iter().map(|y| y.loss.iter().sum::<f64>()).sum::<f64>() / n;
    let sw = tail
        .iter()
        .map(|y| y.sw_loss.iter().sum::<f64>())
        .sum::<f64>()
        / n;
    (mot, sw)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bank::ORDER;

    /// A cycle with k = 2 / 4 / 6 at `a`, `a / 2`, `a / 4` (angle 0).
    fn cyc(a: f64) -> TrapCycle {
        let mut v = vec![Cx::default(); ORDER + 1];
        v[2] = Cx::new(a, 0.0);
        v[4] = Cx::new(0.0, a / 2.0);
        v[6] = Cx::new(-a / 4.0, 0.0);
        TrapCycle {
            v,
            loss: vec![0.0; 3],
        }
    }

    #[test]
    fn the_block_spread_is_each_blocks_mean_against_the_windows() {
        // window of 4 after 2 cycles, blocks of 2: 3 3 | 1 1 -> mean 2
        let c: Vec<TrapCycle> = [9.0, 9.0, 3.0, 3.0, 1.0, 1.0].map(cyc).to_vec();
        let (lo, hi) = block_spread(&c, 4, 2);
        assert!(
            (lo + 0.5).abs() < 1e-12 && (hi - 0.5).abs() < 1e-12,
            "{lo} {hi}"
        );
        let flat: Vec<TrapCycle> = [9.0, 1.0, 1.0, 1.0, 1.0].map(cyc).to_vec();
        assert_eq!(block_spread(&flat, 4, 2), (0.0, 0.0));
    }

    #[test]
    fn the_steady_window_is_the_runs_last_cycles() {
        // a run of 6 cycles, the window the last 4: 9 9 | 1 3 2 0.5
        let c: Vec<TrapCycle> = [9.0, 9.0, 1.0, 3.0, 2.0, 0.5].map(cyc).to_vec();
        let s = steady(&c, 4);
        // the mean of 1, 3, 2 and 0.5 (the first cycles are left out)
        assert!((s.mean[0].re - 1.625).abs() < 1e-12, "{:?}", s.mean);
        assert!((s.mean[1].im - 0.8125).abs() < 1e-12);
        assert!((s.mean[2].re + 0.40625).abs() < 1e-12);
        // the worst k = 2 cycle is the 3 at cycle 3, with its k = 4 and 6
        assert_eq!(s.at, 3);
        assert_eq!(
            s.worst,
            [Cx::new(3.0, 0.0), Cx::new(0.0, 1.5), Cx::new(-0.75, 0.0)]
        );
        // the second half is 2 and 0.5; the smallest is 0.5
        assert_eq!((s.late, s.low), (2.0, 0.5));
    }

    #[test]
    fn a_case_goes_on_the_bench_with_its_largest_k2() {
        let a = [Cx::new(1.0, 0.0), Cx::new(5.0, 0.0), Cx::default()];
        let b = [Cx::new(0.0, -2.0), Cx::default(), Cx::default()];
        let c = [Cx::new(1.5, 0.0), Cx::new(9.0, 0.0), Cx::default()];
        // by |k = 2|, not by k = 4 nor by the real part
        assert_eq!(largest(&[a, b, c]), b);
        assert_eq!(largest(&[c, a]), c);
    }

    #[test]
    fn the_costliest_rail_sets_the_g() {
        let r = [-0.11, 0.14, 0.02, 0.21, -0.3];
        assert_eq!(costliest(&r), (3, 0.21));
        // a negative cost on one rail does not pay for another: each rail's
        // own share, a cost below zero counted as zero
        assert!((own_share(&r) - (0.14 + 0.02 + 0.21) / 5.0).abs() < 1e-15);
        assert_eq!(own_share(&[-0.1, -0.2]), 0.0);
    }

    #[test]
    fn the_even_budget_is_034_of_the_2_degree_cost() {
        assert!((EVEN_BUDGET + 0.66 - 1.0).abs() < 1e-12);
        assert!(within(0.34, 1.0));
        assert!(!within(0.341, 1.0));
        assert!(within(-0.5, 1.0));
        assert!(within(0.68, 2.0) && !within(0.69, 2.0));
        // another device's budget (issue #506)
        let d = crate::bank_margins::Device {
            even: 0.1,
            ..crate::steady_lvt::END_EFFECT_LVT
        };
        assert!(within_on(&d, 0.1, 1.0) && !within_on(&d, 0.11, 1.0));
    }

    #[test]
    fn rotating_evens_places_each_stage_between_its_own_neighbour_rails() {
        let es: [Even; TICKS] = std::array::from_fn(|p| Even {
            amp: [p as f64 + 1.0, 0.0, 0.0],
            phase: [0.0; 3],
        });
        assert_eq!(rot_evens(&es, crate::s2lal::ACT), es);
        let r2 = rot_evens(&es, 2);
        // cell on ACT = 1 sees φ1 on clock 0, φ2 on clock 1, φ3 on clock 2
        assert_eq!(r2[0], es[1]);
        assert_eq!(r2[1], es[2]);
        assert_eq!(r2[2], es[3]);
        let r0 = rot_evens(&es, 0);
        assert_eq!((r0[0], r0[1], r0[2]), (es[7], es[0], es[1]));
    }

    #[test]
    fn delivered_share_weights_each_phase_by_its_delivered_clock_energy() {
        let r = [-0.10, 0.20, 0.30, -0.05, 0.0, 0.0, 0.0, 0.0];
        let d = [1.0, 2.0, 3.0, 4.0, 0.0, 0.0, 0.0, 0.0];
        let (net, cl) = delivered_share(&r, &d);
        // net = (-0.1 + 0.4 + 0.9 - 0.2) / 10 = 0.10; clamped = (0.4 + 0.9) / 10 = 0.13
        assert!((net - 0.10).abs() < 1e-15, "{net}");
        assert!((cl - 0.13).abs() < 1e-15, "{cl}");
        assert_eq!(delivered_share(&r, &[0.0; 8]), (0.0, 0.0));
    }

    #[test]
    fn steady_loss_averages_tail_motional_and_switch_energy_separately() {
        let mk = |m: f64, s: f64| TrapCapCycle {
            v: vec![Cx::default(); ORDER + 1],
            loss: vec![m, 2.0 * m, 3.0 * m],
            sw_loss: vec![s, 2.0 * s, 3.0 * s],
        };
        let cs = [mk(99.0, 88.0), mk(1.0, 0.2), mk(2.0, 0.4)];
        let (mot, sw) = steady_cap_loss(&cs, 2);
        assert!((mot - 9.0).abs() < 1e-12 && (sw - 1.8).abs() < 1e-12);
        let ts: Vec<TrapCycle> = cs.iter().map(TrapCapCycle::as_trap_cycle).collect();
        assert!((steady_trap_loss(&ts, 2) - 9.0).abs() < 1e-12);
    }
}
