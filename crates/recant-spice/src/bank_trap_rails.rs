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

use crate::bank::Cx;
use crate::bank_even::EVENS;
use crate::bank_trap_run::TrapCycle;

/// #426's even budget [I], fraction of the 3rd's 2° cost on #269's bench:
/// what the joint budget's 0.66× ([`crate::bank_relock::JOINT`]) leaves.
pub const EVEN_BUDGET: f64 = 0.34;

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

/// Whether `rise` is within [`EVEN_BUDGET`] of the 3rd's 2° cost `two`.
pub fn within(rise: f64, two: f64) -> bool {
    rise <= EVEN_BUDGET * two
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
    }
}
