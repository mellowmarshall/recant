//! Steady cycles on the cell bench (issue #514's review).
//!
//! **The end effect.** The bench's data drivers and helper clamps `č` are
//! built by [`crate::clocks::Timing::data_with`]: the largest of a FINITE
//! list of per-cycle pulses, each the clock wave inside its window and `0`
//! outside it. The trapezoid is exactly `0` outside its pulse; the harmonic
//! wave is not (it ripples), so in a steady cycle the NEXT cycle's pulse
//! sets part of the wave (`č`'s top near `0.666 V` at `SRAM 0.70 V`). The
//! run's last cycle has no next pulse, so there `č` rises to `Vdd`. The
//! bench measures the second pass of the pattern, which ends with the run:
//! its window holds that last cycle, and the clamp gates take the step's
//! charge (`2.3` points of `D` in the last op at `10 MHz`, `0.009` in a
//! steady op).
//!
//! **The steady window.** [`measure_cycles`] runs [`AFTER`] cycle more
//! than the window needs ([`crate::bank_split::mixed_deck_run`]), so the
//! measured window (the second pass) ends one cycle before the run, and
//! splits every cycle of the run. Its rows have their own keys (`cycles
//! after <n>`); the old rows stay as they were. [`not_periodic`] reads the
//! generated PWL: a source whose value or slope at the window's end is not
//! its value or slope at the window's start.
//!
//! Issue #517: [`measure_cycles`] stays for #514's rows (its key); new
//! code measures through [`crate::cell_steady`], whose key holds the cell,
//! the bench and the metering too.

use crate::asap7::Flavor;
use crate::bank_margin::card_key_on;
use crate::bank_split::{Split, mixed_deck_run, split_of, step_timing};
use crate::bank_step::Step;
use crate::clocks::Timing;
use crate::lal2_sweep::CELL;
use crate::s2lal_bench as sb;
use crate::s2lal_cache::Cache;
use crate::s2lal_load::Fanout;
use crate::s2lal_sweep::Bench;
use std::path::Path;

/// Cycles after the measured window of a steady run.
pub const AFTER: usize = 1;

/// The values a split row holds per cycle.
const PER: usize = 17;

/// The row stored for a run that ngspice stops with "timestep too small",
/// so that a replay reads the failure back and runs nothing.
const STOPPED: f64 = -1.0;

/// The error of a stored [`STOPPED`] row.
pub const STOPPED_ERROR: &str = "ngspice stopped this run: Timestep too small (a stored failure)";

/// Every cycle of one run: its split per cycle (J per op of that cycle).
#[derive(Debug, Clone, PartialEq)]
pub struct Cycles {
    /// Per cycle of the run, from cycle 0.
    pub per: Vec<Split>,
    /// Ops of one pass of the pattern (the window is cycles `ops .. 2 ops`).
    pub ops: usize,
    /// The cell's worst output deviation at the sample times.
    pub swing: f64,
}

impl Cycles {
    /// The measured window (the second pass): the mean of its cycles.
    pub fn window(&self) -> Split {
        mean(&self.per[self.ops..2 * self.ops])
    }

    /// Whether the cell passed its logic check.
    pub fn functional(&self) -> bool {
        self.swing <= sb::SWING_TOL
    }

    fn to_vec(&self) -> Vec<f64> {
        let mut v: Vec<f64> = self.per.iter().flat_map(Split::to_vec).collect();
        v.extend([self.ops as f64, self.swing]);
        v
    }

    fn from_slice(v: &[f64]) -> Result<Cycles, String> {
        if v == [STOPPED] {
            return Err(STOPPED_ERROR.into());
        }
        let n = v.len();
        if n < 2 || !(n - 2).is_multiple_of(PER) {
            return Err(format!("a cycles row has {n} values"));
        }
        let per = v[..n - 2]
            .chunks(PER)
            .map(Split::from_slice)
            .collect::<Result<Vec<_>, _>>()?;
        let ops = v[n - 2] as usize;
        if per.len() < 2 * ops {
            return Err(format!("{} cycles for {ops} ops", per.len()));
        }
        Ok(Cycles {
            per,
            ops,
            swing: v[n - 1],
        })
    }
}

/// The mean of `s`, field by field.
pub fn mean(s: &[Split]) -> Split {
    let n = s.len() as f64;
    let sum = |f: &dyn Fn(&Split) -> f64| s.iter().map(f).sum::<f64>() / n;
    Split {
        ticks: std::array::from_fn(|i| sum(&|x| x.ticks[i])),
        roles: std::array::from_fn(|i| sum(&|x| x.roles[i])),
        sources: std::array::from_fn(|i| sum(&|x| x.sources[i])),
        delivered: sum(&|x| x.delivered),
        loads: sum(&|x| x.loads),
    }
}

/// The split of every cycle of the deck with the rails on `rail` and the
/// gate drives on `gates` at `step`, run `after` cycles past the measured
/// window (`0`: the old bench's run), through `dir/split.tsv`.
pub fn measure_cycles(
    b: &Bench,
    flavor: Flavor,
    dir: &Path,
    (rail, gates): (&Timing, &Timing),
    (step, after): (Step, usize),
) -> Result<Cycles, String> {
    crate::bank_card_key::check_lal2_bench(b, flavor)?;
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut cache = Cache::open(Some(dir.join("split.tsv")))?;
    let bsfx = crate::bank_card_key::bench_suffix(b);
    let card = crate::bank_card_key::model_text(b.tools())?;
    let key = format!(
        "cycles after {after} {} rail {} gates {}{bsfx}",
        step.key(),
        card_key_on(flavor, rail, &card),
        card_key_on(flavor, gates, &card)
    );
    let v = cache.numbers(&key, || {
        let s = b.setup.with_fanout(Fanout::Buffer);
        let mut d = mixed_deck_run(&s, (rail, gates), after);
        d.text = format!("{}{}", step.options(), d.text);
        let at = step_timing(rail, gates);
        let (o, tab) = match sb::run_deck_at(b.tools(), &s, CELL, at, &d, &[], step.tmax(rail)) {
            Err(e) if e.contains("Timestep too small") => return Ok(vec![STOPPED]),
            r => r?,
        };
        let c = rail.cycle();
        let per = (0..d.cycles)
            .map(|k| {
                let w = (k as f64 * c, (k + 1) as f64 * c);
                let ok = sb::outcome_over(&tab, (CELL, at), &d, w)?;
                split_of(&tab, d.netlist.devices(), rail, (w.0, 1), &ok)
            })
            .collect::<Result<Vec<_>, _>>()?;
        let ops = d.pattern.len();
        Ok(Cycles {
            per,
            ops,
            swing: o.swing_error,
        }
        .to_vec())
    })?;
    Cycles::from_slice(&v)
}

/// The points `(t, v)` of a deck line's `PWL(...)`, if it has one.
pub fn pwl_points(line: &str) -> Option<Vec<(f64, f64)>> {
    let body = line.split_once("PWL(")?.1.trim_end().strip_suffix(')')?;
    let mut vals = body.split_whitespace().filter_map(|w| w.parse().ok());
    let mut pts = Vec::with_capacity(body.len() / 28);
    while let (Some(t), Some(v)) = (vals.next(), vals.next()) {
        pts.push((t, v));
    }
    recant_meter::charge(recant_meter::Unit::DeckScan, pts.len() as u64);
    Some(pts)
}

/// The value of the PWL `p` at `t` (held at the ends).
pub fn pwl_at(p: &[(f64, f64)], t: f64) -> f64 {
    if p.is_empty() {
        return 0.0;
    }
    let k = p.partition_point(|x| x.0 <= t);
    match k {
        0 => p[0].1,
        k if k == p.len() => p[k - 1].1,
        k => {
            let ((a, va), (b, vb)) = (p[k - 1], p[k]);
            va + (vb - va) * (t - a) / (b - a)
        }
    }
}

/// The sources of `text` whose value at `t1`, or whose slope over the `dt`
/// before `t1`, differs from that at `t0` by more than `tol` volts (the
/// slope as its change over `dt`): the sources not periodic over the window
/// `[t0, t1]`.
pub fn not_periodic(text: &str, (t0, t1): (f64, f64), dt: f64, tol: f64) -> Vec<String> {
    text.lines()
        .filter_map(|l| Some((l.split(' ').next()?, pwl_points(l)?)))
        .filter(|(_, p)| {
            let at = |t: f64| pwl_at(p, t);
            let (v0, v1) = (at(t0), at(t1));
            let (s0, s1) = (v0 - at(t0 - dt), v1 - at(t1 - dt));
            (v1 - v0).abs() > tol || (s1 - s0).abs() > tol
        })
        .map(|(n, _)| n.to_string())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clocks::Shape;
    use crate::harmonic::Bank;

    fn setup() -> sb::Setup {
        let d = |m: &str| crate::devices::Device {
            model: m.into(),
            l: 2.1e-8,
            nfin: 1,
        };
        sb::Setup {
            pair: crate::devices::Pair {
                nmos: d("nmos_sram"),
                pmos: d("pmos_sram"),
            },
            temp: 25.0,
            gate_cap: 1e-16,
            fanout: Fanout::Buffer,
            family: crate::lal2::Family::Lal2,
        }
    }

    /// The window of a deck: the second pass, and a PWL sample's spacing.
    fn window(d: &sb::Deck, t: &Timing) -> ((f64, f64), f64) {
        let ops = d.pattern.len() as f64;
        ((ops * t.cycle(), 2.0 * ops * t.cycle()), t.tick() / 40.0)
    }

    #[test]
    fn the_old_bench_window_ends_off_cycle_on_the_bank_and_the_steady_one_does_not() {
        let s = setup();
        for (vdd, ramp) in [(0.7, 1e-8), (0.6, 1e-7)] {
            let h = Timing::new(vdd, ramp).with_shape(Shape::Harmonic(Bank::ideal(9)));
            let tr = Timing::new(vdd, ramp);
            // the old run: the helper clamp is not periodic over the window
            let old = mixed_deck_run(&s, (&h, &h), 0);
            let (w, dt) = window(&old, &h);
            let bad = not_periodic(&old.text, w, dt, 1e-6);
            assert!(bad.iter().any(|n| n.starts_with("Vcl")), "{bad:?}");
            // by how much: 0.666 → 0.700 V at 0.70 V (4.86 % of Vdd)
            let cl = old.text.lines().find(|l| l.starts_with("Vcl")).unwrap();
            let p = pwl_points(cl).unwrap();
            let jump = (pwl_at(&p, w.1) - pwl_at(&p, w.0)) / vdd;
            assert!(jump > 0.04 && jump < 0.06, "{jump}");
            // one cycle after the window: every source is periodic over it
            for (r, g) in [(&h, &h), (&tr, &h), (&h, &tr)] {
                let new = mixed_deck_run(&s, (r, g), AFTER);
                assert_eq!(new.cycles, old.cycles + 1);
                let (w, dt) = window(&new, &h);
                assert_eq!(not_periodic(&new.text, w, dt, 1e-6), Vec::<String>::new());
            }
            // the trapezoid is periodic over the old window too
            let t = mixed_deck_run(&s, (&tr, &tr), 0);
            let (w, _) = window(&t, &tr);
            assert_eq!(
                not_periodic(&t.text, w, tr.ramp / 40.0, 1e-6),
                Vec::<String>::new()
            );
        }
    }

    #[test]
    fn an_old_run_is_the_old_bench_deck_word_for_word() {
        let s = setup();
        let h = Timing::new(0.7, 1e-8).with_shape(Shape::Harmonic(Bank::ideal(9)));
        let tr = Timing::new(0.7, 1e-8);
        for (r, g) in [(&h, &h), (&tr, &h), (&h, &tr), (&tr, &tr)] {
            let a = crate::bank_split::mixed_deck(&s, r, g);
            let b = mixed_deck_run(&s, (r, g), 0);
            assert_eq!((a.text, a.cycles), (b.text, b.cycles));
        }
    }

    fn split(x: f64) -> Split {
        Split {
            ticks: [x; 8],
            roles: [x, 2.0 * x, 3.0 * x],
            sources: [x, 0.0, 2.0 * x, 0.0],
            delivered: 10.0 * x,
            loads: 0.5 * x,
        }
    }

    #[test]
    fn the_window_is_the_mean_of_the_second_pass() {
        let c = Cycles {
            per: [1.0, 2.0, 3.0, 5.0, 100.0].map(split).to_vec(),
            ops: 2,
            swing: 0.01,
        };
        // cycles 2 and 3, not the cycle after the window
        assert_eq!(c.window(), split(4.0));
        assert_eq!(Cycles::from_slice(&c.to_vec()).unwrap(), c);
        assert!(Cycles::from_slice(&c.to_vec()[1..]).is_err());
        // a stored failure reads back as ngspice's stop, with no run
        let e = Cycles::from_slice(&[STOPPED]).unwrap_err();
        assert!(e.contains("Timestep too small"), "{e}");
        assert!(
            c.functional()
                && !Cycles {
                    swing: 0.031,
                    ..c.clone()
                }
                .functional()
        );
        assert_eq!(mean(&[split(1.0), split(3.0)]), split(2.0));
    }

    #[test]
    fn a_pwl_reads_back_and_interpolates() {
        let p = pwl_points("Vx x 0 PWL(0 0 1e-9 1 2e-9 1)").unwrap();
        assert_eq!(p, vec![(0.0, 0.0), (1e-9, 1.0), (2e-9, 1.0)]);
        assert!((pwl_at(&p, 0.5e-9) - 0.5).abs() < 1e-12);
        assert_eq!((pwl_at(&p, 3e-9), pwl_at(&p, -1.0)), (1.0, 0.0));
        assert!(pwl_points("N0 a b c d nmos").is_none());
        // a ramp is not periodic over a window across it; a flat is
        let t = "Vx x 0 PWL(0 0 1e-9 1 2e-9 1 3e-9 1)\n";
        assert_eq!(not_periodic(t, (0.5e-9, 2.5e-9), 0.1e-9, 1e-6), vec!["Vx"]);
        assert!(not_periodic(t, (2e-9, 3e-9), 0.1e-9, 1e-6).is_empty());
        // the same value at both ends, rising at one and falling at the other
        let tri = "Vy y 0 PWL(0 0 1e-9 1 2e-9 0 3e-9 1)\n";
        assert_eq!(
            not_periodic(tri, (0.5e-9, 1.5e-9), 0.1e-9, 1e-6),
            vec!["Vy"]
        );
        assert!(not_periodic(tri, (0.5e-9, 2.5e-9), 0.1e-9, 1e-6).is_empty());
    }

    #[test]
    fn pwl_guards_empty_odd_and_duplicate_time_knots() {
        assert_eq!(pwl_points("Vx x 0 PWL()"), Some(Vec::new()));
        assert_eq!(
            pwl_points("Vx x 0 PWL(0 1 2 3 4)"),
            Some(vec![(0.0, 1.0), (2.0, 3.0)])
        );
        assert_eq!(pwl_at(&[], 0.5), 0.0);
        assert!(not_periodic("Vx x 0 PWL()\n", (0.0, 1.0), 0.1, 1e-6).is_empty());
        let dup = [(0.0, 0.0), (1.0, 2.0), (1.0, 4.0), (2.0, 6.0)];
        assert_eq!(pwl_at(&dup, 1.0), 4.0);
        let step = [(1.0, 2.0), (1.0, 4.0)];
        assert_eq!(pwl_at(&step, 1.0), 4.0);
    }
}
