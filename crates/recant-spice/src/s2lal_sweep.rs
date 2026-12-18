//! The S2LAL energy-vs-ramp sweep (issue #88, binary `recant-s2lal`): every
//! cell at every ramp time, supply and flavor (TT, 25 °C) at both loads, the
//! measured leakage, the conventional inverter at the same cycle time, the
//! harness checks, and the fits that summarize each curve
//! ([`crate::s2lal_report`] writes them out).
//!
//! The fits are in [`crate::s2lal_fit`].

use std::collections::BTreeMap;
use std::path::Path;

use crate::asap7::Flavor;
use crate::clocks::{Shape, Timing};
use crate::deck::Tools;
use crate::energy::Flow;
use crate::lal2::Family;
use crate::s2lal::Cell;
use crate::s2lal_bench::{self, Outcome, Setup};
use crate::s2lal_cache::Cache;
use crate::s2lal_leakage::{self, Leak};
use crate::s2lal_load::{self, Fanout};
use crate::s2lal_reference::{self, Cmos};
use crate::sweep_cache_key;
use crate::tgate_sweep;

/// Ramp times, seconds: the 1/T range, the minimum (0.2–0.9 ns) and the
/// leakage rise beyond it (10 ns, in the first sweep, added only more of the
/// same linear rise and the longest runs).
pub const RAMPS: [f64; 9] = [
    10e-12, 20e-12, 50e-12, 100e-12, 200e-12, 500e-12, 1e-9, 2e-9, 5e-9,
];

/// Supplies, volts (the #16 range where LVT and SLVT T-gates conduct): the
/// functional, null-cycle and leakage runs.
pub const VDDS: [f64; 3] = [0.5, 0.6, 0.7];

/// Supplies of the energy-vs-ramp grid, volts (the ends of [`VDDS`]; cut
/// from three to keep the run within the shared host's budget).
pub const SWEEP_VDDS: [f64; 2] = [0.5, 0.7];

/// The supply of the own-load runs, volts.
pub const OWN_LOAD_VDD: f64 = 0.7;

/// Flavors.
pub const FLAVORS: [Flavor; 2] = [Flavor::Lvt, Flavor::Slvt];

/// The ramp time of the functional table, seconds.
pub const FUNCTIONAL_RAMP: f64 = 1e-9;

/// Ramps of the per-phase energy table (0.7 V, buffer load), seconds.
pub const PHASE_RAMPS: [f64; 2] = [100e-12, 1e-9];

/// The RC check: R (Ω), C (F) and ramps (s; multiples of τ = 10 ps).
pub const RC: (f64, f64, [f64; 9]) = (
    10e3,
    1e-15,
    [
        1e-12, 3e-12, 10e-12, 30e-12, 100e-12, 300e-12, 1e-9, 3e-9, 10e-9,
    ],
);

/// Largest relative error of the RC check's net dissipation.
pub const RC_TOL: f64 = 0.01;

/// Conservation: largest residual as a fraction of the net.
pub const CONS_TOL: f64 = 1e-6;

/// Conservation cases (cell, ramp) at 0.7 V; the CSWAP is left out because
/// its 624 metering sources make the waveform file hundreds of megabytes.
pub const CONS_CASES: [(Cell, f64); 5] = [
    (Cell::Buffer, 20e-12),
    (Cell::Buffer, 200e-12),
    (Cell::Buffer, 2e-9),
    (Cell::And, 200e-12),
    (Cell::Latch, 200e-12),
];

/// Gates of the conventional inverter's loads: fan-out 1 and the
/// downstream-buffer load of the cells.
pub const CMOS_GATES: [usize; 2] = [2, s2lal_load::BUFFER_GATES];

/// A flavor at TT, 25 °C, ready to run cells.
#[derive(Debug)]
pub struct Bench {
    /// The T-gate bench in the #86 configuration (LVT TT shifts, bare
    /// 1-fin INVx1 devices; see [`tgate_sweep::Bench::lvt_tt_bare`]).
    pub tg: tgate_sweep::Bench,
    /// Devices, temperature and the buffer load.
    pub setup: Setup,
}

impl Bench {
    /// Load `flavor` from the tools directory `t`.
    pub fn load(t: &Path, flavor: Flavor) -> Result<Bench, String> {
        let tg = tgate_sweep::Bench::lvt_tt_bare(t, flavor, "TT")?;
        let gate_cap = s2lal_load::gate_cap(t, flavor, tg.cell.nmos.nfin)?;
        let setup = Setup {
            pair: tg.cell.with_nfin(1),
            temp: tg.liberty_temp(),
            gate_cap,
            fanout: Fanout::Buffer,
            family: Family::S2lal,
        };
        Ok(Bench { tg, setup })
    }

    /// The same bench building cells of `family`.
    pub fn of_family(self, family: Family) -> Bench {
        let setup = Setup {
            family,
            ..self.setup
        };
        Bench { setup, ..self }
    }

    /// The simulator tools.
    pub fn tools(&self) -> &Tools {
        &self.tg.tools.tools
    }

    /// Run `cell` at `t` with fan-out `f`; `null` adds null cycles.
    pub fn run(
        &self,
        cell: Cell,
        t: &Timing,
        f: Fanout,
        meter: bool,
        null: bool,
    ) -> Result<Outcome, String> {
        let s = self.setup.with_fanout(f);
        s2lal_bench::run_deck(
            self.tools(),
            &s,
            cell,
            t,
            &s2lal_bench::deck(&s, cell, t, meter, null),
        )
    }

    /// The conventional inverter at `vdd` driving `gates` 1-fin gates, with
    /// the cells' cycle time at `ramp`.
    pub fn cmos(&self, vdd: f64, ramp: f64, gates: usize) -> Result<Cmos, String> {
        let s = &self.setup;
        let period = Timing::new(vdd, ramp).cycle();
        s2lal_reference::cmos(
            self.tools(),
            &s.pair,
            s.temp,
            vdd,
            gates as f64 * s.gate_cap,
            period,
        )
    }
}

/// One sweep point.
#[derive(Debug, Clone, PartialEq)]
pub struct Point {
    /// The cell.
    pub cell: Cell,
    /// The flavor.
    pub flavor: Flavor,
    /// The output load.
    pub fanout: Fanout,
    /// The clocks.
    pub timing: Timing,
    /// The result.
    pub outcome: Outcome,
}

/// One conventional inverter point.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CmosPoint {
    /// The flavor.
    pub flavor: Flavor,
    /// Supply, volts.
    pub vdd: f64,
    /// The cells' ramp whose cycle time it runs at, seconds.
    pub ramp: f64,
    /// Load gates.
    pub gates: usize,
    /// The result.
    pub cmos: Cmos,
}

/// Everything the report shows.
#[derive(Debug, Default)]
pub struct Results {
    /// The 1-fin gate capacitance of each flavor, farads.
    pub gate_cap: Vec<(Flavor, f64)>,
    /// Gates on each input rail of each cell.
    pub gates: Vec<(Cell, BTreeMap<String, usize>)>,
    /// RC check: ramp, measured flow, closed-form loss per ramp.
    pub rc: Vec<(f64, Flow, f64)>,
    /// Conservation runs (metered, 0.7 V, buffer load).
    pub cons: Vec<(Flavor, Cell, f64, Outcome)>,
    /// The sweep.
    pub points: Vec<Point>,
    /// Null-cycle functional runs at [`FUNCTIONAL_RAMP`] (buffer load).
    pub null: Vec<Point>,
    /// The conventional inverter.
    pub cmos: Vec<CmosPoint>,
    /// Measured leakage of each cell, flavor and supply.
    pub leak: Vec<(Cell, Flavor, f64, Leak)>,
    /// Measured leakage power of the conventional inverter, W.
    pub cmos_leak: Vec<(Flavor, f64, f64)>,
    /// The buffer (LVT, 0.7 V) with the ω + 3ω clocks.
    pub sine: Vec<(f64, Outcome)>,
}

impl Results {
    /// The sweep point of `cell`, flavor `f`, load `l`, supply and ramp.
    pub fn point(&self, cell: Cell, f: Flavor, l: Fanout, vdd: f64, ramp: f64) -> Option<&Point> {
        self.points.iter().find(|p| {
            p.cell == cell
                && p.flavor == f
                && p.fanout == l
                && p.timing.vdd == vdd
                && p.timing.ramp == ramp
        })
    }

    /// The conventional inverter point.
    pub fn cmos_at(&self, f: Flavor, vdd: f64, ramp: f64, gates: usize) -> Option<&Cmos> {
        self.cmos
            .iter()
            .find(|c| c.flavor == f && c.vdd == vdd && c.ramp == ramp && c.gates == gates)
            .map(|c| &c.cmos)
    }

    /// The measured leakage of `cell`.
    pub fn leak_of(&self, cell: Cell, f: Flavor, vdd: f64) -> Option<&Leak> {
        self.leak
            .iter()
            .find(|l| l.0 == cell && l.1 == f && l.2 == vdd)
            .map(|l| &l.3)
    }

    /// The conventional inverter's leakage power, W.
    pub fn cmos_leak_of(&self, f: Flavor, vdd: f64) -> Option<f64> {
        self.cmos_leak
            .iter()
            .find(|l| l.0 == f && l.1 == vdd)
            .map(|l| l.2)
    }
}

/// Whether the sweep runs `cell` with load `l` at `vdd` and `ramp`: at a
/// supply outside [`SWEEP_VDDS`] and for the inverter (the buffer circuit
/// with its output symbols relabelled; identical energies) only the
/// buffer-load point at [`FUNCTIONAL_RAMP`]; the own load only at
/// [`OWN_LOAD_VDD`], where it differs from the buffer load, and not for the
/// OR (the AND with every input complemented; identical energies over all
/// combinations).
pub fn swept(s: &Setup, cell: Cell, l: Fanout, vdd: f64, ramp: f64) -> bool {
    if (cell == Cell::Inverter || !SWEEP_VDDS.contains(&vdd)) && ramp != FUNCTIONAL_RAMP {
        return false;
    }
    if l == Fanout::Buffer {
        return true;
    }
    SWEEP_VDDS.contains(&vdd)
        && vdd == OWN_LOAD_VDD
        && cell != Cell::Inverter
        && cell != Cell::Or
        && has_own_load(s, cell)
}

/// Whether `cell` has an own load different from the buffer load.
pub fn has_own_load(s: &Setup, cell: Cell) -> bool {
    s.loads(cell) != s.with_fanout(Fanout::Own).loads(cell)
}

/// The cache key of a cell run.
fn key(cell: Cell, f: Flavor, l: Fanout, t: &Timing, meter: bool, null: bool) -> String {
    format!(
        "{} {} {} {} {:e} {:e} {:?} meter {meter} null {null}",
        cell.name(),
        f.lib(),
        l.name(),
        t.vdd,
        t.ramp,
        t.flat,
        t.shape
    )
}

/// Run every check and the sweep, one ngspice run at a time, taking finished
/// runs from `cache` and adding new ones to it; `log` gets a line per run.
pub fn run_all(t: &Path, cache: &mut Cache, log: impl Fn(&str)) -> Result<Results, String> {
    let benches: Vec<(Flavor, Bench)> = FLAVORS
        .into_iter()
        .map(|f| Ok((f, Bench::load(t, f)?)))
        .collect::<Result<_, String>>()?;
    let mut r = Results::default();
    let b0 = &benches[0].1;
    for cell in Cell::ALL {
        r.gates.push((
            cell,
            s2lal_load::input_gates(Family::S2lal, cell, &b0.setup.pair),
        ));
    }
    for ramp in RC.2 {
        let rk =
            sweep_cache_key::rc_key(&format!("rc {ramp:e}"), b0.tools(), 0.7, (RC.0, RC.1), ramp)?;
        let x = cache.numbers(&rk, || {
            let (f, e) = s2lal_reference::rc(b0.tools(), 0.7, RC.0, RC.1, ramp)?;
            Ok(vec![f.delivered, f.returned, e])
        })?;
        let f = Flow {
            delivered: x[0],
            returned: x[1],
        };
        r.rc.push((ramp, f, x[2]));
    }
    for (f, b) in &benches {
        r.gate_cap.push((*f, b.setup.gate_cap));
        let cell_run =
            |cache: &mut Cache, cell: Cell, t: &Timing, l: Fanout, meter: bool, null: bool| {
                let s = b.setup.with_fanout(l);
                let d = s2lal_bench::deck(&s, cell, t, meter, null);
                let k = sweep_cache_key::cell_deck_key(
                    &key(cell, *f, l, t, meter, null),
                    b.tools(),
                    &s,
                    t,
                    &d,
                )?;
                let o = cache.outcome(&k, || s2lal_bench::run_deck(b.tools(), &s, cell, t, &d))?;
                log(&format!(
                    "{} {} {} {} {:e}{}{}: {:.4} aJ, swing {:.4}",
                    f.lib(),
                    cell.name(),
                    l.name(),
                    t.vdd,
                    t.ramp,
                    if meter { " metered" } else { "" },
                    if null { " null" } else { "" },
                    o.per_op() * 1e18,
                    o.swing_error
                ));
                Ok::<Outcome, String>(o)
            };
        for (cell, ramp) in CONS_CASES {
            let o = cell_run(
                cache,
                cell,
                &Timing::new(0.7, ramp),
                Fanout::Buffer,
                true,
                false,
            )?;
            r.cons.push((*f, cell, ramp, o));
        }
        for vdd in VDDS {
            let ilk = sweep_cache_key::inverter_leak_key(
                &format!("cmos-leak {} {vdd}", f.lib()),
                b.tools(),
                &b.setup.pair,
                b.setup.temp,
                vdd,
            )?;
            let p = cache.numbers(&ilk, || {
                Ok(vec![s2lal_leakage::inverter(
                    b.tools(),
                    &b.setup.pair,
                    b.setup.temp,
                    vdd,
                )?])
            })?;
            r.cmos_leak.push((*f, vdd, p[0]));
            for cell in Cell::ALL {
                let lk = sweep_cache_key::cell_leak_key(
                    &format!("leak {} {} {vdd}", cell.name(), f.lib()),
                    b,
                    cell,
                    vdd,
                )?;
                let leak =
                    cache.leak(&lk, || s2lal_leakage::cell(b.tools(), &b.setup, cell, vdd))?;
                r.leak.push((cell, *f, vdd, leak));
                let timing = Timing::new(vdd, FUNCTIONAL_RAMP);
                let outcome = cell_run(cache, cell, &timing, Fanout::Buffer, false, true)?;
                r.null.push(Point {
                    cell,
                    flavor: *f,
                    fanout: Fanout::Buffer,
                    timing,
                    outcome,
                });
            }
            for ramp in RAMPS {
                let timing = Timing::new(vdd, ramp);
                for cell in Cell::ALL {
                    for l in [Fanout::Buffer, Fanout::Own] {
                        if !swept(&b.setup, cell, l, vdd, ramp) {
                            continue;
                        }
                        let outcome = cell_run(cache, cell, &timing, l, false, false)?;
                        r.points.push(Point {
                            cell,
                            flavor: *f,
                            fanout: l,
                            timing,
                            outcome,
                        });
                    }
                }
                for gates in CMOS_GATES {
                    if !SWEEP_VDDS.contains(&vdd) {
                        break;
                    }
                    let ck = sweep_cache_key::cmos_key(
                        &format!("cmos {} {vdd} {ramp:e} {gates}", f.lib()),
                        b,
                        vdd,
                        ramp,
                        gates,
                    )?;
                    let cmos = cache.cmos(&ck, || b.cmos(vdd, ramp, gates))?;
                    r.cmos.push(CmosPoint {
                        flavor: *f,
                        vdd,
                        ramp,
                        gates,
                        cmos,
                    });
                }
            }
        }
    }
    for ramp in RAMPS {
        let timing = Timing::new(0.7, ramp).with_shape(Shape::FlatTopSine);
        let s = b0.setup.with_fanout(Fanout::Buffer);
        let d = s2lal_bench::deck(&s, Cell::Buffer, &timing, false, false);
        let k = sweep_cache_key::cell_deck_key(
            &key(
                Cell::Buffer,
                Flavor::Lvt,
                Fanout::Buffer,
                &timing,
                false,
                false,
            ),
            b0.tools(),
            &s,
            &timing,
            &d,
        )?;
        let o = cache.outcome(&k, || {
            s2lal_bench::run_deck(b0.tools(), &s, Cell::Buffer, &timing, &d)
        })?;
        r.sine.push((ramp, o));
    }
    Ok(r)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swept_points() {
        let d = |m: &str| crate::devices::Device {
            model: m.into(),
            l: 2e-8,
            nfin: 1,
        };
        let s = Setup {
            pair: crate::devices::Pair {
                nmos: d("nmos_lvt"),
                pmos: d("pmos_lvt"),
            },
            temp: 25.0,
            gate_cap: 1e-16,
            fanout: Fanout::Buffer,
            family: Family::S2lal,
        };
        let (lo, hi) = (0.5, 0.7);
        assert!(swept(
            &s,
            Cell::Inverter,
            Fanout::Buffer,
            lo,
            FUNCTIONAL_RAMP
        ));
        assert!(!swept(&s, Cell::Inverter, Fanout::Buffer, hi, RAMPS[0]));
        // the buffer's own load equals the buffer load
        assert!(!swept(&s, Cell::Buffer, Fanout::Own, hi, RAMPS[0]));
        assert!(swept(&s, Cell::And, Fanout::Own, hi, RAMPS[0]));
        assert!(!swept(&s, Cell::And, Fanout::Own, lo, RAMPS[0]));
        assert!(!swept(&s, Cell::Or, Fanout::Own, hi, RAMPS[0]));
        assert!(swept(&s, Cell::Or, Fanout::Buffer, lo, RAMPS[0]));
        // 0.6 V: only the functional point
        assert!(swept(&s, Cell::Cswap, Fanout::Buffer, 0.6, FUNCTIONAL_RAMP));
        assert!(!swept(&s, Cell::Cswap, Fanout::Buffer, 0.6, RAMPS[0]));
        assert!(!swept(&s, Cell::Cswap, Fanout::Own, 0.6, FUNCTIONAL_RAMP));
    }
}
