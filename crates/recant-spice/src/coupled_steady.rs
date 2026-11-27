//! The coupled 8-phase decks on a steady window (issue #520, step 1).
//!
//! [`crate::bank_phases::measure`] runs `waves + 1` cycles and takes
//! cycles `1 … waves` ([`crate::bank_cosim::cosim_cycles`]), so its window
//! ends with the run. The coupled deck is the block deck with every rail
//! banked ([`crate::bank_cosim_coupled::coupled_deck`]): the sustainers are
//! sine and DC current sources, periodic by construction; the PWL sources
//! left are the chain's helper clamps, driven inputs and extra sources.
//! [`crate::bank_phases::measure_window`] with `after = 1` measures the
//! same cycles on a run one wave longer, so the window ends one cycle
//! before the run. The Tier 1 tests here read the deck's own text: which
//! sources over the window differ from a run that goes on.

use crate::clocks::Timing;

/// #142's design `G` (`[Each, Shared]` × `[low, high]`, `Random`, ideal
/// traps) at `10 MHz` and at `1 MHz`, from the code's coupled window
/// (`tests/bank_recentre_block.rs`; `1 MHz`:
/// [`crate::bank_gate_drives::BLOCK_G`]`[0]`).
pub const KEPT_G: [[[f64; 2]; 2]; 2] = [
    [[0.9432, 0.9639], [0.9343, 0.9402]],
    [[0.9664, 0.9765], [0.9630, 0.9655]],
];

/// The largest balance residual of a coupled run allowed: per rail its
/// sum over the window over the window's motional loss, and per cycle over
/// that cycle's delivered energy ([`crate::bank_cosim::CoCycle::residual`]).
pub const RESIDUAL: [f64; 2] = [0.04, 0.006];

/// One pick's step-1 figures: η (`[stored, steady]` × `[plain, trapped]` ×
/// `[Each, Shared]` × `[low, high]`) and #142's `G` (`[stored, steady]` ×
/// `[Each, Shared]` × `[low, high]`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Window {
    /// η of the plain (G's base) and the trapped (η′) decks.
    pub eta: [[[[f64; 2]; 2]; 2]; 2],
    /// `G` from those η.
    pub g: [[[f64; 2]; 2]; 2],
}

/// Step 1's result per pick (`10 MHz`, `1 MHz`; `Random`, the code's
/// step, `tests/coupled_steady.rs`): the largest move of η from the code's
/// window to the steady window on the plain and on the trapped deck (any
/// driver, either efficiency end), and the largest move of #142's `G`.
/// The run-to-run error is `0`: the stored 20-wave plain deck at `10 MHz`
/// gives the 7-wave run's η over cycles `1 … 6` bit for bit. Every `G` end
/// stays within `2.5e-6` of the kept one, under the `1e-4` of the pins.
pub const MOVE: [[f64; 3]; 2] = [
    [2.167e-8, 5.116e-9, 4.494e-7],
    [4.353e-8, 2.091e-7, 2.460e-6],
];

/// The `10 MHz` block (`Random`, `ramp/40`, the 8 rails' kept energy over
/// cycles `1 … 16`, points of `D`): the bank's and the trapezoid's, on the
/// code's window and on a run one wave longer (`Ctx::after_waves = 1`).
/// The same to `0.0001` points, as #514 found at `1 MHz`.
pub const BLOCK_10: [[f64; 2]; 2] = [[1.3961, 1.3961], [1.3926, 1.3926]];

/// Whether `got` is the pinned [`MOVE`] row `pin` within `1 %` (the paired
/// near miss: a move of half or twice the size fails).
pub fn same_move(got: [f64; 3], pin: [f64; 3]) -> bool {
    got.iter().zip(pin).all(|(g, p)| (g / p - 1.0).abs() < 0.01)
}

/// Whether every entry of `a` is within `tol` of `b`'s.
pub fn near(a: [[f64; 2]; 2], b: [[f64; 2]; 2], tol: f64) -> bool {
    (0..2).all(|d| (0..2).all(|k| (a[d][k] - b[d][k]).abs() <= tol))
}

/// The sources of the coupled deck `short` whose PWL wave over `(t0, t1)`
/// differs from the same source's in `long` (a run that goes on) by more
/// than `tol` volts, with the largest difference (V, to 0.1 mV).
pub fn moved_sources(
    short: &str,
    long: &str,
    (t0, t1): (f64, f64),
    tol: f64,
) -> Vec<(String, f64)> {
    use crate::bank_steady::{pwl_at, pwl_points};
    let pwl = |d: &str| -> Vec<(String, Vec<(f64, f64)>)> {
        d.lines()
            .filter_map(|l| Some((l.split(' ').next()?.to_string(), pwl_points(l)?)))
            .collect()
    };
    let (a, b) = (pwl(short), pwl(long));
    let mut out = Vec::new();
    for (name, p) in &a {
        let q = &b.iter().find(|x| &x.0 == name).expect("the same sources").1;
        let d = (0..=400)
            .map(|k| t0 + (t1 - t0) * k as f64 / 400.0)
            .map(|t| (pwl_at(p, t) - pwl_at(q, t)).abs())
            .fold(0.0, f64::max);
        if d > tol {
            out.push((name.clone(), (1e4 * d).round() / 1e4));
        }
    }
    out
}

/// The first time in `(t0, t1)` (sampled at `n` points) where one of the
/// PWL sources `names` of `short` differs from the same source in `long` by
/// more than `tol` volts; `None` if none does.
pub fn first_moved(
    (short, long): (&str, &str),
    names: &[&str],
    (t0, t1): (f64, f64),
    (tol, n): (f64, usize),
) -> Option<f64> {
    use crate::bank_steady::{pwl_at, pwl_points};
    let get = |d: &str, name: &str| -> Vec<(f64, f64)> {
        let l = d
            .lines()
            .find(|l| l.split(' ').next() == Some(name))
            .expect("the source");
        pwl_points(l).expect("a PWL source")
    };
    let pairs: Vec<_> = names
        .iter()
        .map(|m| (get(short, m), get(long, m)))
        .collect();
    (0..=n)
        .map(|k| t0 + (t1 - t0) * k as f64 / n as f64)
        .find(|&t| {
            pairs
                .iter()
                .any(|(p, q)| (pwl_at(p, t) - pwl_at(q, t)).abs() > tol)
        })
}

/// The deck lines that are not PWL sources, in order.
pub fn other_lines(deck: &str) -> Vec<&str> {
    deck.lines().filter(|l| !l.contains("PWL(")).collect()
}

/// Whether every sine source `I… SIN(0 A F 0 0 PHASE)` of `deck` holds a
/// whole number of its periods in a window of `cycles` cycles of `t`
/// (to `1e-6` of a period), and how many there are.
pub fn sines_periodic(deck: &str, t: &Timing, cycles: usize) -> (bool, usize) {
    let fs: Vec<f64> = deck
        .lines()
        .filter_map(|l| {
            l.split_once(" SIN(")?
                .1
                .split_whitespace()
                .nth(2)?
                .parse()
                .ok()
        })
        .collect();
    let w = cycles as f64 * t.cycle();
    let whole = fs.iter().all(|f| {
        let n = f * w;
        (n - n.round()).abs() < 1e-6
    });
    (whole, fs.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bank::{C_REF, Cx, Load};
    use crate::bank_cosim::{self as bc, Drive, Pattern, Split};
    use crate::bank_cosim_coupled::{Banked, coupled_deck};
    use crate::bank_cosim_jobs::block_body;
    use crate::bank_cosim_run::{COSIM_WAVES, design};
    use crate::bank_trace::Stage;
    use crate::clocks::{Shape, TICKS};
    use crate::lal2_prefix as px;

    fn sram_pair() -> crate::devices::Pair {
        let d = |m: &str| crate::devices::Device {
            model: m.into(),
            l: 2.1e-8,
            nfin: 1,
        };
        crate::devices::Pair {
            nmos: d("nmos_sram"),
            pmos: d("pmos_sram"),
        }
    }

    /// The coupled deck of pick `i` (0: 10 MHz, 1: 1 MHz) over `waves`
    /// waves, the gate drives on the trapezoid when `trap`, every rail
    /// banked with a stand-in split and drive (they do not touch the PWL
    /// sources).
    fn coupled(i: usize, waves: usize, trap: bool) -> (String, Timing) {
        let stage = Stage::of_data().unwrap();
        let d = design(i, &stage);
        let t = bc::timing(&px::PICKS[i]);
        let g = t.with_shape(Shape::Trapezoid);
        let chain = px::chain(&Pattern::Random.waves(waves));
        let block = block_body((&chain, &sram_pair(), None), (&t, trap.then_some(&g)), None);
        let n = d.bank.harmonics().count();
        let rails: Vec<Banked> = (0..TICKS)
            .map(|ph| Banked {
                ph,
                split: Split {
                    c_block: 7e-15,
                    replicas: 1000,
                    rest: Load {
                        c: C_REF - 7e-12,
                        tau: stage.tau,
                    },
                },
                drive: Drive {
                    j: vec![Cx::new(1e-6, 2e-7); n],
                    dc: 1e-7,
                },
                control: None,
                even: None,
            })
            .collect();
        (coupled_deck(&block, &d, &t, &rails).unwrap(), t)
    }

    /// Per pick and gate wave: the sources that move over the window's
    /// last cycle and over the whole window, between the run of `waves +
    /// after` waves and a run one wave longer.
    fn moved(i: usize, trap: bool, after: usize) -> [Vec<(String, f64)>; 2] {
        moved_from(i, trap, after).0
    }

    /// [`moved`], and the first time (in cycles) any moved source is off
    /// (sampled every `0.001` cycle over the window).
    fn moved_from(i: usize, trap: bool, after: usize) -> ([Vec<(String, f64)>; 2], Option<f64>) {
        let w = COSIM_WAVES;
        let ((a, t), (b, _)) = (coupled(i, w + after, trap), coupled(i, w + after + 1, trap));
        let c = t.cycle();
        // the sustainers, the netlist and the starts are the same text
        assert_eq!(other_lines(&a), other_lines(&b));
        assert_eq!(sines_periodic(&a, &t, w), (true, TICKS * 5));
        let all = moved_sources(&a, &b, (c, (w + 1) as f64 * c), 1e-4);
        let names: Vec<&str> = all.iter().map(|m| m.0.as_str()).collect();
        let span = (c, (w + 1) as f64 * c);
        let at = first_moved((&a, &b), &names, span, (1e-4, 1000 * w)).map(|x| x / c);
        let last = moved_sources(&a, &b, (w as f64 * c, (w + 1) as f64 * c), 1e-4);
        ([last, all], at)
    }

    /// The code's coupled run (after 0, Random, 6 waves) at pick `i` with
    /// the off-period input's move `mv`: on the bank's wave two driven
    /// inputs lack the next wave's pulse over the window's last cycle and a
    /// third moves by 0.4 mV (other inputs than the 16-wave block's `Va_0h`
    /// / `Vb_1h`: the data differ); the trapezoid's gate drives are 0
    /// outside their pulses, so nothing moves on them.
    fn code_window(i: usize, mv: f64) {
        let n = |s: &str, v: f64| (s.to_string(), v);
        let off = vec![n("Va_1h", mv), n("Vb_0h", mv), n("Vpn_1h", 0.0004)];
        let (m, at) = moved_from(i, false, 0);
        assert_eq!(m, [off.clone(), off], "pick {i}");
        // only the next pulse's onset: off over the last ~0.11 T (from 6.892 T)
        assert!(at.is_some_and(|x| x > 6.88 && x < 6.90), "{at:?}");
        assert_eq!(moved(i, true, 0), [vec![], vec![]], "pick {i}, trapezoid");
    }

    #[test]
    #[ignore = "tier2"]
    fn tier2_the_code_window_holds_two_driven_inputs_off_at_10_mhz() {
        let _budget = recant_meter_budgets::budget!();
        code_window(0, 0.034);
    }

    #[test]
    fn the_code_window_holds_two_driven_inputs_off_at_1_mhz() {
        code_window(1, 0.0292);
    }

    /// One wave more (after 1): over the same cycles every source is the
    /// one of a run that goes on, on both gate waves, at pick `i`.
    fn steady_window(i: usize) {
        for trap in [false, true] {
            assert_eq!(moved(i, trap, 1), [vec![], vec![]], "pick {i}, {trap}");
        }
    }

    #[test]
    #[ignore = "tier2"]
    fn tier2_one_wave_more_ends_the_window_steady_at_10_mhz() {
        let _budget = recant_meter_budgets::budget!();
        steady_window(0);
    }

    #[test]
    fn one_wave_more_ends_the_window_steady_at_1_mhz() {
        steady_window(1);
    }

    #[test]
    fn the_kept_g_is_the_merged_one() {
        assert_eq!(KEPT_G[1], crate::bank_gate_drives::BLOCK_G[0]);
        assert!(near(KEPT_G[0], [[0.9432, 0.9639], [0.9343, 0.9402]], 0.0));
        assert!(!near(KEPT_G[0], KEPT_G[1], 1e-4));
        assert_eq!(RESIDUAL, [0.04, 0.006]);
        // step 1's moves: η by at most 2.1e-7, G by at most 2.5e-6
        let flat: Vec<f64> = MOVE.iter().flatten().copied().collect();
        assert!(flat.iter().all(|m| *m > 0.0 && *m < 2.5e-6), "{flat:?}");
        assert!(same_move(MOVE[1], [4.353e-8, 2.091e-7, 2.460e-6]));
        assert!(!same_move([2.2e-8, 5.1e-9, 9e-7], MOVE[0]));
        assert!(!same_move(MOVE[0].map(|x| x / 2.0), MOVE[0]));
        assert!(MOVE.iter().all(|m| m[2] < 1e-4 / 40.0));
        // the 10 MHz block: each window the same; the bank keeps 0.0035 pt more
        assert!(BLOCK_10.iter().all(|r| r[0] == r[1]));
        assert_eq!(BLOCK_10.map(|r| (r[0] * 1e4).round()), [13961.0, 13926.0]);
    }

    #[test]
    fn the_checks_see_a_moved_source_and_a_broken_sine() {
        let (a, t) = coupled(1, COSIM_WAVES, false);
        // a source moved by 1 mV inside the window is found
        let line = a.lines().find(|l| l.starts_with("Va_0h ")).unwrap();
        let p = crate::bank_steady::pwl_points(line).unwrap();
        let shifted: Vec<String> = p
            .iter()
            .flat_map(|(x, v)| [format!("{x:e}"), format!("{:e}", v + 1e-3)])
            .collect();
        let b = a.replace(line, &format!("Va_0h Va_0h 0 PWL({})", shifted.join(" ")));
        let c = t.cycle();
        assert_eq!(
            moved_sources(&a, &b, (c, 2.0 * c), 1e-4),
            [("Va_0h".to_string(), 0.001)]
        );
        // a sine off its harmonic is not whole over the window
        let f = format!("{:e}", 1e6);
        let sine = a
            .lines()
            .find(|l| l.contains(" SIN(") && l.contains(&f))
            .unwrap();
        let broken = a.replace(sine, &sine.replace(&f, "1.0001e6"));
        assert!(!sines_periodic(&broken, &t, COSIM_WAVES).0);
    }
}
