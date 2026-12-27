//! The one steady entry point of the cell bench (issue #517).
//!
//! **Why.** Issue #514 found that a cell-bench window that ends with the
//! run carries an end effect on every wave that is not `0` outside its
//! pulse (the harmonic bank, `FlatTopSine`): the data drivers and the
//! ideal helper clamps `č` come from a finite list of per-cycle pulses
//! ([`crate::clocks::Timing::data_with`]), so the run's last cycle is not
//! a steady one ([`crate::bank_steady`]). New code measures a
//! non-trapezoid wave on a cell bench only through [`measure`].
//!
//! **The window.** The run lasts the two passes of the pattern and
//! [`AFTER`] cycle more; the measured window is the second pass, so it
//! ends one cycle before the run, and every source of the deck is periodic
//! over it ([`periodic`], asserted in Tier 1 on the deck's own text for
//! every datapath cell). The logic checks (the swing at the sample times
//! and the tracking) are judged on the run up to the window's end: the
//! warm-up pass and the window, not the cycle after it.
//!
//! **The key** ([`crate::steady_key::key`]) holds the window ([`AFTER`]), the step
//! ([`Step::key`]), the cell, whether the run is metered, the bench (its
//! flavor, temperature, and a fingerprint of its devices and threshold
//! shifts: `Bench::load(SRAM)` and `vf::bench(SRAM)` differ), both waves,
//! and the card. So no row replays under another step, window, cell or
//! bench. The old-window rows (`margin.tsv`, `split.tsv`, the `vf` rows of
//! #274) stay in the store as the end-effect record; their keys never
//! match this one (Tier 1).

use crate::bank_split::{Split, mixed_deck_of, split_of, step_timing};
use crate::bank_step::Step;
use crate::clocks::Timing;
use crate::energy::Table;
use crate::s2lal::Cell;
use crate::s2lal_bench::{self as sb, Outcome, SWING_TOL, TRACK_TOL};
use crate::s2lal_cache::Cache;
use crate::s2lal_load::Fanout;
use crate::s2lal_sweep::Bench;
use std::path::Path;

/// Cycles after the measured window.
pub const AFTER: usize = crate::bank_steady::AFTER;

/// The OpenMP threads of a steady run: one (a cell bench is small; the
/// waveform is the same at every count, [`crate::s2lal_tran::NGSPICE_THREADS`]).
pub const THREADS: usize = 1;

/// One steady run: the outcome over the steady window and its checks.
#[derive(Debug, Clone, PartialEq)]
pub struct Steady {
    /// The sources' and loads' energy over the window (the second pass);
    /// its swing and tracking are over the run up to the window's end.
    pub outcome: Outcome,
    /// The tracking deviation over the window alone (fraction of `Vdd`;
    /// `0` where the wave has no tracking check).
    pub window: f64,
    /// With metering, the split of every cycle of the run (else empty).
    pub cycles: Vec<Split>,
}

impl Steady {
    /// #274's margin used ([`crate::vdd_flavor_pick::used`]): the larger
    /// of the swing (every cycle up to the window's end) and the tracking
    /// over the window, fractions of their tolerances.
    pub fn used(&self) -> f64 {
        (self.outcome.swing_error / SWING_TOL).max(self.window / TRACK_TOL)
    }

    /// The net energy per operation over the window, J.
    pub fn per_op(&self) -> f64 {
        self.outcome.per_op()
    }

    /// The power clock's delivered energy per operation, J.
    pub fn delivered(&self) -> f64 {
        self.outcome.power_clock().delivered / self.outcome.ops as f64
    }

    /// The metered split of the window (the mean of its cycles).
    pub fn split(&self) -> Option<Split> {
        let n = self.outcome.ops;
        (self.cycles.len() >= 2 * n).then(|| crate::bank_steady::mean(&self.cycles[n..2 * n]))
    }

    /// Whether every metered cycle conserves (devices and loads equal to
    /// the sources' net within `tol` of the net); `false` unmetered.
    pub fn conserved(&self, tol: f64) -> bool {
        !self.cycles.is_empty() && self.cycles.iter().all(|c| c.conserved(tol))
    }

    /// The largest change of a cycle's net from the same input in the
    /// warm-up pass, fraction of the delivered energy (a settled run: `0`).
    /// Cycle 0 starts from the DC operating point and is left out: for the
    /// buffer (2 ops) it is cycle 3 against cycle 1 (#514's rule R1).
    pub fn drift(&self) -> Option<f64> {
        let n = self.outcome.ops;
        let d = self.delivered();
        (self.cycles.len() >= 2 * n).then(|| {
            (n + 1..2 * n)
                .map(|k| (self.cycles[k].net() - self.cycles[k - n].net()).abs() / d)
                .fold(0.0, f64::max)
        })
    }
}

/// The deck of `cell` on the bench setup `s` with the rails on `rail` and
/// the gate drives on `gates` (one wave: the same), [`AFTER`] cycle past
/// the window, at `step`.
pub fn deck(
    s: &sb::Setup,
    (cell, meter): (Cell, bool),
    waves: (&Timing, &Timing),
    step: Step,
) -> sb::Deck {
    deck_after(s, (cell, meter), waves, (step, AFTER))
}

/// [`deck`] with `after` cycles past the window (`0`: the old bench's run,
/// whose window ends with it: the end-effect record).
pub fn deck_after(
    s: &sb::Setup,
    (cell, meter): (Cell, bool),
    waves: (&Timing, &Timing),
    (step, after): (Step, usize),
) -> sb::Deck {
    let mut d = mixed_deck_of(&s.with_fanout(Fanout::Buffer), (cell, meter), waves, after);
    d.text = format!("{}{}", step.options(), d.text);
    d
}

/// The steady window of a deck on `rail`: the second pass, seconds.
pub fn window(d: &sb::Deck, rail: &Timing) -> (f64, f64) {
    let ops = d.pattern.len() as f64;
    (ops * rail.cycle(), 2.0 * ops * rail.cycle())
}

/// The sources of deck `d` not periodic over its window (a PWL's value
/// and slope at the window's end against its start, within [`SLACK`]:
/// [`crate::bank_steady::not_periodic`]).
pub fn periodic(d: &sb::Deck, rail: &Timing, gates: &Timing) -> Vec<String> {
    let grid = if gates.shape == crate::clocks::Shape::Trapezoid {
        rail
    } else {
        gates
    };
    let dt = grid.tick() / 40.0;
    crate::bank_steady::not_periodic(&d.text, window(d, rail), dt, SLACK)
}

/// The slack of [`periodic`], volts: the PWL knot times are written with
/// 7 significant digits, so on the 16-cycle CSWAP run a knot time is off by
/// up to `5e-14 s` and a slope over one knot by up to about `3e-6 V`; the
/// end effect it must find is `0.034 V` (`č` at `SRAM 0.70 V`).
pub const SLACK: f64 = 1e-4;

/// The rows of `tab` up to the first time at or after `t1`.
pub fn until(tab: &Table, t1: f64) -> Result<Table, String> {
    let time = crate::s2lal_tran::col(tab, "time")?;
    let n = time.partition_point(|&x| x < t1).min(time.len() - 1) + 1;
    Ok(tab
        .iter()
        .map(|(k, v)| (k.clone(), v[..n.min(v.len())].to_vec()))
        .collect())
}

/// The steady run of `cell` on bench `b` with the rails on `rail` and the
/// gate drives on `gates`, at `step`, metered or not, through the store
/// `dir/steady.tsv`. A run that ngspice stops is stored as its error and
/// read back as that error, with no run.
pub fn measure(
    b: &Bench,
    (cell, meter): (Cell, bool),
    dir: &Path,
    waves: (&Timing, &Timing),
    step: Step,
) -> Result<Steady, String> {
    measure_after(b, (cell, meter), dir, waves, (step, AFTER))
}

/// [`measure`] `after` cycles past the window: `0` measures the old window
/// (it ends with the run), as the end-effect record beside a steady figure;
/// never a steady figure (its key starts `old after 0`).
pub fn measure_after(
    b: &Bench,
    (cell, meter): (Cell, bool),
    dir: &Path,
    (rail, gates): (&Timing, &Timing),
    (step, after): (Step, usize),
) -> Result<Steady, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut cache = Cache::open(Some(dir.join("steady.tsv")))?;
    let card = crate::bank_card_key::model_text(b.tools())?;
    let k = crate::steady_key::key_after(
        &crate::steady_key::bench_key(b),
        (cell, meter),
        (rail, gates),
        (step, after),
        &card,
    );
    let kn = format!("window {k}");
    if let Some(e) = cache.error(&k) {
        return Err(e);
    }
    let miss = || Err::<Outcome, String>("not stored".into());
    if let (Ok(o), Ok(v)) = (
        cache.outcome(&k, miss),
        cache.numbers(&kn, || Err("not stored".into())),
    ) {
        return from_row(o, &v);
    }
    let s = b.setup.with_fanout(Fanout::Buffer);
    let d = deck_after(&s, (cell, meter), (rail, gates), (step, after));
    let at = step_timing(rail, gates);
    let (o, tab) = match sb::run_deck_on(
        b.tools(),
        (&s, cell, at),
        &d,
        &[],
        (step.tmax(rail), THREADS),
    ) {
        Err(e) if e.contains("Timestep too small") => {
            let reason = e
                .lines()
                .find(|l| l.contains("Timestep too small"))
                .unwrap_or(&e);
            cache.put_error(&k, reason.trim())?;
            return Err(e);
        }
        r => r?,
    };
    let (w, ops) = (window(&d, rail), d.pattern.len());
    let tr = until(&tab, w.1)?;
    let fam = s.family;
    let swing = crate::s2lal_checks::swing(&tr, fam, cell, at, &d.pattern, 2 * ops)?;
    let track = crate::s2lal_checks::track(&tr, fam, cell, at, &d.pattern, 2 * ops)?;
    let win = crate::s2lal_checks::track_from(&tr, fam, cell, at, &d.pattern, 2 * ops, w.0)?;
    let o = Outcome {
        swing_error: swing.0,
        worst: swing.1,
        track,
        ..o
    };
    let mut v = vec![win.map_or(0.0, |x| x.0)];
    if meter {
        let c = rail.cycle();
        for j in 0..d.cycles {
            let wj = (j as f64 * c, (j + 1) as f64 * c);
            let oj = sb::outcome_over(&tab, (cell, at), &d, wj)?;
            v.extend(split_of(&tab, d.netlist.devices(), rail, (wj.0, 1), &oj)?.to_vec());
        }
    }
    let o = cache.outcome(&k, || Ok(o))?;
    let v = cache.numbers(&kn, || Ok(v))?;
    from_row(o, &v)
}

/// A stored run from its outcome and its numbers (the window's tracking,
/// then 17 values per metered cycle).
fn from_row(outcome: Outcome, v: &[f64]) -> Result<Steady, String> {
    let (&window, rest) = v.split_first().ok_or("an empty steady row")?;
    if !rest.len().is_multiple_of(17) {
        return Err(format!("a steady row has {} cycle values", rest.len()));
    }
    let cycles = rest
        .chunks(17)
        .map(Split::from_slice)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Steady {
        outcome,
        window,
        cycles,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clocks::Shape;
    use crate::harmonic::Bank;
    use crate::vdd_flavor_pick::DATAPATH_CELLS;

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

    #[test]
    fn every_source_of_every_datapath_cell_is_periodic_over_the_steady_window() {
        let s = setup();
        for (vdd, ramp) in [(0.7, 1e-8), (0.6, 1e-7)] {
            let h = Timing::new(vdd, ramp).with_shape(Shape::Harmonic(Bank::ideal(9)));
            let tr = Timing::new(vdd, ramp);
            // every cell at 10 MHz; the buffer at 1 MHz (the other cells at
            // 1 MHz: the next test)
            let cells: &[Cell] = if vdd > 0.65 {
                &DATAPATH_CELLS
            } else {
                &[Cell::Buffer]
            };
            for &cell in cells {
                // the mixed decks of the buffer at 10 MHz; else the bank's wave
                let pairs = if vdd > 0.65 && cell == Cell::Buffer {
                    vec![(&h, &h), (&tr, &h), (&h, &tr), (&tr, &tr)]
                } else {
                    vec![(&h, &h)]
                };
                for &(r, g) in &pairs {
                    // the meters add 0 V sources only: the sources' PWLs
                    // are the same (the buffer is checked metered too)
                    let meter = cell == Cell::Buffer;
                    let d = deck(&s, (cell, meter), (r, g), Step::trap(3200));
                    assert_eq!(d.cycles, 2 * d.pattern.len() + AFTER);
                    assert_eq!(periodic(&d, r, g), Vec::<String>::new(), "{cell:?} {meter}");
                }
                // the paired near miss: the old run (the window ends with
                // the run) is off-period on the bank's wave (every cell at
                // 10 MHz, the buffer at 1 MHz)
                if vdd > 0.65 || cell == Cell::Buffer {
                    let old = mixed_deck_of(&s, (cell, false), (&h, &h), 0);
                    assert!(!periodic(&old, &h, &h).is_empty(), "{cell:?}");
                }
            }
        }
    }

    #[test]
    fn the_other_datapath_cells_are_periodic_at_1_mhz() {
        let s = setup();
        let h = Timing::new(0.6, 1e-7).with_shape(Shape::Harmonic(Bank::ideal(9)));
        for cell in [Cell::And, Cell::Latch, Cell::Cswap] {
            let d = deck(&s, (cell, false), (&h, &h), Step::trap(3200));
            assert_eq!(periodic(&d, &h, &h), Vec::<String>::new(), "{cell:?}");
        }
    }

    fn check_error_waves_periodic(points: &[(f64, f64)], sample_only: bool) {
        // the waves the margins, the joint budget and the Evens prices run
        use crate::bank_margin::{EVEN, Error};
        let s = setup();
        let rot = [
            EVEN.scale(0.5),
            EVEN,
            EVEN.turned(1.0),
            EVEN,
            EVEN,
            EVEN.scale(2.0),
            EVEN,
            EVEN,
        ];
        let errors = [
            Error::Phase(9, 45.0),
            Error::Amp(3, 50.0),
            Error::Even(EVEN.scale(2.0)),
            Error::Evens(rot),
            Error::Joint {
                set: crate::bank_margins::SRAM_070.set,
                phase: 0.15,
                amp: 0.15,
                pflip: 3,
                aflip: 9,
            },
        ];
        for &(vdd, ramp) in points {
            for (i, e) in errors
                .iter()
                .enumerate()
                .filter(|(i, _)| !sample_only || *i == 0 || *i + 1 == errors.len())
            {
                let _ = i;
                let w = Timing::new(vdd, ramp).with_shape(e.shape());
                // the buffer on every wave; the CSWAP (17 cycles) on the Evens
                // and the joint wave at 10 MHz
                let long = !sample_only
                    && vdd > 0.65
                    && matches!(e, Error::Evens(_) | Error::Joint { .. });
                let cells: &[Cell] = if long {
                    &[Cell::Buffer, Cell::Cswap]
                } else {
                    &[Cell::Buffer]
                };
                for &cell in cells {
                    let d = deck(&s, (cell, false), (&w, &w), Step::trap(3200));
                    assert_eq!(periodic(&d, &w, &w), Vec::<String>::new(), "{cell:?} {e:?}");
                }
            }
        }
    }

    #[test]
    fn error_waves_sample_is_periodic() {
        check_error_waves_periodic(&[(0.7, 1e-8)], true);
    }

    #[cfg(feature = "opt-in")]
    #[test]
    #[ignore = "audit: periodic SPICE deck/bank sweep"]
    fn every_error_wave_of_the_margins_and_the_evens_is_periodic_too() {
        check_error_waves_periodic(&[(0.7, 1e-8), (0.6, 1e-7)], false);
    }

    #[test]
    fn a_deck_is_the_bench_deck_with_its_step_and_one_cycle_more() {
        let s = setup();
        let h = Timing::new(0.7, 1e-8).with_shape(Shape::Harmonic(Bank::ideal(9)));
        let g = deck(&s, (Cell::Buffer, true), (&h, &h), Step::gear(800));
        let t = deck(&s, (Cell::Buffer, true), (&h, &h), Step::trap(800));
        assert_eq!(&g.text[".options method=gear\n".len()..], t.text);
        let b = crate::bank_split::mixed_deck_run(&s, (&h, &h), AFTER);
        assert_eq!((t.text.as_str(), t.cycles), (b.text.as_str(), b.cycles));
        assert_eq!(window(&t, &h), (2.0 * h.cycle(), 4.0 * h.cycle()));
        assert_eq!(
            deck_after(&s, (Cell::Latch, false), (&h, &h), (Step::trap(400), 0)).cycles,
            2 * crate::s2lal::pattern(Cell::Latch, false).len()
        );
        let logic = deck(&s, (Cell::Buffer, false), (&h, &h), Step::trap(800));
        assert!(!logic.text.contains("Vml") && t.text.contains("Vml"));
    }

    fn split(x: f64) -> Split {
        Split {
            ticks: [x; 8],
            roles: [x, 2.0 * x, 5.0 * x],
            sources: [x, 0.0, 7.0 * x, 0.0],
            delivered: 10.0 * x,
            loads: 0.0,
        }
    }

    fn outcome(ops: usize, swing: f64) -> Outcome {
        Outcome {
            ops,
            phases: vec![crate::energy::Flow::default(); 8],
            data: Default::default(),
            supply: Default::default(),
            clamps: Default::default(),
            swing_error: swing,
            worst: String::new(),
            track: None,
            devices: None,
            loads: 0.0,
            transistors: 1,
            points: 1,
        }
    }

    #[test]
    fn a_row_reads_back_and_judges_its_window() {
        let mut v = vec![0.04];
        for x in [1.0, 2.0, 3.0, 2.5, 100.0] {
            v.extend(split(x).to_vec());
        }
        let s = from_row(outcome(2, 0.006), &v).unwrap();
        assert_eq!(s.cycles.len(), 5);
        // the window is cycles 2 and 3, not the cycle after it
        assert_eq!(
            s.split().unwrap(),
            crate::bank_steady::mean(&[split(3.0), split(2.5)])
        );
        assert!(s.conserved(1e-12));
        // #274's used: the larger share of the two tolerances
        assert!((s.used() - 0.4).abs() < 1e-12);
        let swung = Steady {
            outcome: outcome(2, 0.027),
            ..s.clone()
        };
        assert!((swung.used() - 0.9).abs() < 1e-12);
        assert!(from_row(outcome(2, 0.0), &v[..v.len() - 1]).is_err());
        assert!(from_row(outcome(2, 0.0), &[]).is_err());
        // settledness: cycle 3 against cycle 1 (cycle 0, from the DC
        // point, left out), over the power clock's delivered energy
        let mut o = outcome(2, 0.0);
        o.phases[0].delivered = 160.0;
        let d = Steady {
            outcome: o,
            ..s.clone()
        };
        assert!(
            (d.drift().unwrap() - 4.0 / 80.0).abs() < 1e-12,
            "{:?}",
            d.drift()
        );
        let bare = from_row(outcome(2, 0.0), &[0.0]).unwrap();
        assert!(bare.split().is_none() && !bare.conserved(1.0) && bare.drift().is_none());
    }

    #[test]
    fn the_logic_checks_stop_at_the_windows_end() {
        let mut tab = Table::new();
        tab.insert("time".into(), vec![0.0, 1.0, 2.0, 3.0, 4.0]);
        tab.insert("v(x)".into(), vec![0.0, 1.0, 2.0, 3.0, 4.0]);
        let t = until(&tab, 2.5).unwrap();
        assert_eq!(t["time"], vec![0.0, 1.0, 2.0, 3.0]);
        assert_eq!(until(&tab, 2.0).unwrap()["v(x)"], vec![0.0, 1.0, 2.0]);
        assert_eq!(until(&tab, 9.0).unwrap()["time"].len(), 5);
    }
}
