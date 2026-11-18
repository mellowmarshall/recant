//! The time step of the harmonic cell-bench runs (issue #514, item 1).
//!
//! [`measure`] keeps the bench's old window (the second pass, which ends
//! with the run): on the bank's wave that window holds the helper clamp's
//! off-period end ([`crate::bank_steady`]), so its absolute figures carry
//! that end effect besides the step bias. The steady window is
//! [`crate::bank_steady::measure_cycles`].
//!
//! The harmonic decks run at a largest step of `tick / 400`
//! ([`crate::s2lal_bench::HARMONIC_STEPS_PER_TICK`]); the trapezoid at
//! `ramp / 40`. Issue #510's re-check found the nominal bank's net moving
//! by `−0.03` to `−0.04` points of `D` at `tick / 800`. Here every deck of
//! [`crate::bank_split::mixed_deck`] (a plain deck is a mixed deck with one
//! wave) runs at a given [`Step`]: `tick / N` for every wave, the
//! trapezoid too, with ngspice's trapezoidal rule (its default) or Gear's.
//! The PWL knots stay at [`crate::clocks::HARMONIC_SAMPLES_PER_TICK`]: the
//! wave does not change, only the simulator's step.
//!
//! **The rule** (run notes, before the runs): a figure converges at the
//! coarsest step whose value is within [`MOVE`] of the value at every finer
//! step run ([`converged_at`]); the converged figure is the finest step's.
//!
//! The store is `split.tsv` (the rows of [`crate::bank_split`]), keyed by the
//! step and the method in front of both waves' bench keys, so no stored row
//! of another step is read.

use crate::asap7::Flavor;
use crate::bank_margin::card_key_on;
use crate::bank_split::{Split, mixed_deck, split_of, step_timing};
use crate::clocks::Timing;
use crate::lal2_sweep::CELL;
use crate::s2lal_bench as sb;
use crate::s2lal_cache::Cache;
use crate::s2lal_load::Fanout;
use crate::s2lal_sweep::Bench;
use std::path::Path;

/// The steps run, simulator steps per tick (`tick / N`).
pub const STEPS: [u32; 4] = [400, 800, 1600, 3200];

/// The convergence threshold: `0.005` points of `D` (issue #510's search
/// threshold), a fraction of `D`.
pub const MOVE: f64 = 5e-5;

/// The integration method of the transient.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    /// ngspice's default trapezoidal rule.
    Trap,
    /// Gear's second-order rule (`.options method=gear`).
    Gear,
}

/// The step of a run: `tick / per_tick` with `method`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Step {
    /// Simulator steps per tick.
    pub per_tick: u32,
    /// The integration method.
    pub method: Method,
}

impl Step {
    /// `tick / n` with the trapezoidal rule.
    pub const fn trap(n: u32) -> Step {
        Step {
            per_tick: n,
            method: Method::Trap,
        }
    }

    /// `tick / n` with Gear's rule.
    pub const fn gear(n: u32) -> Step {
        Step {
            per_tick: n,
            method: Method::Gear,
        }
    }

    /// The largest step at `t`, seconds.
    pub fn tmax(&self, t: &Timing) -> f64 {
        t.tick() / self.per_tick as f64
    }

    /// The deck lines that set the method (none for ngspice's default).
    pub fn options(&self) -> &'static str {
        match self.method {
            Method::Trap => "",
            Method::Gear => ".options method=gear\n",
        }
    }

    /// The store-key prefix.
    pub fn key(&self) -> String {
        let m = match self.method {
            Method::Trap => "trap",
            Method::Gear => "gear",
        };
        format!("step tick/{} {m}", self.per_tick)
    }
}

/// The picks' own cell bench: [`crate::vdd_flavor::bench`]'s calibrated
/// `SRAM` device (never `Bench::load`, which puts `LVT`'s threshold shifts
/// on any flavor), its device fit stored in `dir/bench.tsv`; an error unless
/// its card is the block's kept one ([`crate::bank_card_key::KEPT`]`[0]`).
pub fn pick_bench(tools: &Path, dir: &Path) -> Result<Bench, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut cache = Cache::open(Some(dir.join("bench.tsv")))?;
    let cond = crate::vdd_flavor::Cond::TYPICAL;
    let b = crate::vdd_flavor::bench(tools, &mut cache, Flavor::Sram, cond)?;
    kept_card(&crate::bank_card_key::model_text(b.tools())?)?;
    Ok(b)
}

/// An error unless `card` is the block's kept `SRAM` card.
pub fn kept_card(card: &str) -> Result<(), String> {
    let (name, fp) = crate::bank_card_key::KEPT[0];
    match crate::lal2_chain_jobs::fingerprint(card) {
        x if x == fp => Ok(()),
        x => Err(format!(
            "the bench's card {x:016x} is not the block's ({name})"
        )),
    }
}

/// The deck of [`mixed_deck`] at `step`: its method's options first.
pub fn deck_at(s: &sb::Setup, (rail, gates): (&Timing, &Timing), step: Step) -> sb::Deck {
    let mut d = mixed_deck(s, rail, gates);
    d.text = format!("{}{}", step.options(), d.text);
    d
}

/// The metered split of the deck with the rails on `rail` and the gate
/// drives on `gates` (one wave: both the same) at `step`, through the store
/// `dir/split.tsv`.
pub fn measure(
    b: &Bench,
    flavor: Flavor,
    dir: &Path,
    (rail, gates): (&Timing, &Timing),
    step: Step,
) -> Result<Split, String> {
    crate::bank_card_key::check_lal2_bench(b, flavor)?;
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut cache = Cache::open(Some(dir.join("split.tsv")))?;
    let bsfx = crate::bank_card_key::bench_suffix(b);
    let card = crate::bank_card_key::model_text(b.tools())?;
    let key = format!(
        "split {} rail {} gates {}{bsfx}",
        step.key(),
        card_key_on(flavor, rail, &card),
        card_key_on(flavor, gates, &card)
    );
    let v = cache.numbers(&key, || {
        let s = b.setup.with_fanout(Fanout::Buffer);
        let d = deck_at(&s, (rail, gates), step);
        let at = step_timing(rail, gates);
        let (o, tab) = sb::run_deck_at(b.tools(), &s, CELL, at, &d, &[], step.tmax(rail))?;
        let ops = d.pattern.len();
        let w = (ops as f64 * rail.cycle(), ops);
        let mut v = split_of(&tab, d.netlist.devices(), rail, w, &o)?.to_vec();
        v.extend([
            o.swing_error,
            o.track.map_or(-1.0, |x| x.0),
            o.points as f64,
        ]);
        Ok(v)
    })?;
    Split::from_slice(&v[..v.len() - 3])
}

/// The coarsest step of `fs` (`(steps per tick, value)`, any order) whose
/// value is within `tol` of the value at every finer step; `None` when only
/// the finest step does (nothing finer was run to judge it).
pub fn converged_at(fs: &[(u32, f64)], tol: f64) -> Option<u32> {
    let mut v = fs.to_vec();
    v.sort_by_key(|x| x.0);
    let n = v.len();
    (0..n.saturating_sub(1))
        .find(|&i| v[i + 1..].iter().all(|x| (x.1 - v[i].1).abs() <= tol))
        .map(|i| v[i].0)
}

/// The observed order of convergence from three values at steps halving in
/// turn: `log2(|f1 − f2| / |f2 − f3|)`; `None` when a difference is 0.
pub fn order(f1: f64, f2: f64, f3: f64) -> Option<f64> {
    let (a, b) = ((f1 - f2).abs(), (f2 - f3).abs());
    (a > 0.0 && b > 0.0).then(|| (a / b).log2())
}

/// Richardson's estimate of the zero-step value from the values `f1`, `f2`
/// at a step and its half, for order `p`: `f2 + (f2 − f1) / (2^p − 1)`.
pub fn extrapolate(f1: f64, f2: f64, p: f64) -> f64 {
    f2 + (f2 - f1) / (2f64.powf(p) - 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clocks::Shape;
    use crate::harmonic::Bank;

    #[test]
    fn a_step_is_its_share_of_the_tick_and_its_method() {
        let t = Timing::new(0.7, 1e-8);
        assert!((Step::trap(800).tmax(&t) - t.tick() / 800.0).abs() < 1e-24);
        assert_eq!(Step::trap(400).options(), "");
        assert_eq!(Step::gear(400).options(), ".options method=gear\n");
        assert_eq!(Step::trap(1600).key(), "step tick/1600 trap");
        assert_ne!(Step::gear(1600).key(), Step::trap(1600).key());
        // the tick/400 step is the harmonic deck's own
        let h = t.with_shape(Shape::Harmonic(Bank::ideal(9)));
        assert!((Step::trap(400).tmax(&h) - sb::tmax(&h)).abs() < 1e-24);
        assert_eq!(STEPS, [400, 800, 1600, 3200]);
        assert_eq!(MOVE, 5e-5);
    }

    #[test]
    fn a_gear_deck_carries_its_method_and_a_trap_deck_none() {
        let s = sb::Setup {
            pair: crate::devices::Pair {
                nmos: crate::devices::Device {
                    model: "nmos_sram".into(),
                    l: 2.1e-8,
                    nfin: 1,
                },
                pmos: crate::devices::Device {
                    model: "pmos_sram".into(),
                    l: 2.1e-8,
                    nfin: 1,
                },
            },
            temp: 25.0,
            gate_cap: 1e-16,
            fanout: Fanout::Buffer,
            family: crate::lal2::Family::Lal2,
        };
        let h = Timing::new(0.7, 1e-8).with_shape(Shape::Harmonic(Bank::ideal(9)));
        let g = deck_at(&s, (&h, &h), Step::gear(800));
        let t = deck_at(&s, (&h, &h), Step::trap(800));
        assert!(g.text.starts_with(".options method=gear\n"));
        assert!(!t.text.contains("method="));
        assert_eq!(&g.text[".options method=gear\n".len()..], t.text);
    }

    #[test]
    fn a_figure_converges_where_no_finer_step_moves_it_more_than_the_rule() {
        let fs = [
            (400, 1.0e-2),
            (800, 0.97e-2),
            (1600, 0.9655e-2),
            (3200, 0.9652e-2),
        ];
        // 400 → finest moves 3.5e-4, 800 → 4.8e-5: converged at 800
        assert_eq!(converged_at(&fs, MOVE), Some(800));
        // with a tighter rule only 1600 holds
        assert_eq!(converged_at(&fs, 1e-5), Some(1600));
        // the finest alone never counts
        assert_eq!(converged_at(&fs, 0.0), None);
        // order does not matter
        let mut r = fs;
        r.reverse();
        assert_eq!(converged_at(&r, MOVE), Some(800));
        // a step within the rule of the next but not of the finest fails
        let drift = [(400, 0.0), (800, 4e-5), (1600, 8e-5)];
        assert_eq!(converged_at(&drift, MOVE), Some(800));
        assert_eq!(converged_at(&drift, 3.9e-5), None);
        // a move of exactly the rule meets it
        assert_eq!(converged_at(&[(400, 0.0), (800, 0.5)], 0.5), Some(400));
    }

    #[test]
    fn only_the_kept_card_passes() {
        let card = crate::bank_card_key::sample_card(1.80);
        let e = kept_card(&card).unwrap_err();
        assert!(e.contains("is not the block's"), "{e}");
    }

    #[test]
    fn the_order_and_the_extrapolation_recover_a_known_series() {
        // f(h) = 1 + 3 h²: second order
        let f = |h: f64| 1.0 + 3.0 * h * h;
        let p = order(f(1.0), f(0.5), f(0.25)).unwrap();
        assert!((p - 2.0).abs() < 1e-12, "{p}");
        assert!((extrapolate(f(0.5), f(0.25), p) - 1.0).abs() < 1e-12);
        // first order: g(h) = 2 − h
        let g = |h: f64| 2.0 - h;
        let q = order(g(1.0), g(0.5), g(0.25)).unwrap();
        assert!((q - 1.0).abs() < 1e-12);
        assert!((extrapolate(g(0.5), g(0.25), q) - 2.0).abs() < 1e-12);
        assert_eq!(order(1.0, 1.0, 0.5), None);
    }
}
