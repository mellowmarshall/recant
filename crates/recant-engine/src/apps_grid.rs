//! App 1, `grid_phasor_monitor` (#45): the energy of one grid cycle of a
//! grid sensor. Each grid cycle runs its four stages [`GRID_KERNELS`]
//! once each on the array: the 64-point Q15 FFT (the phasor), the IEEE
//! 519 harmonic detector on that FFT's own output (its power and
//! decision lane runs, [`crate::apps_grid_harmonic`]), the 114-byte
//! ChaCha20 packet and its CRC-32. The FFT, ChaCha20 and CRC-32 are the
//! report kernels ([`crate::cases::all`]).
//!
//! **Ledger.** The grid cycle's energy is the sum of the stages'
//! [`crate::ledger::Ledger::of`] totals at every stage-2 operating point (pick and every
//! η of its set) and both modes, against the exact sum of the matching
//! Baseline A rows ([`crate::baseline::rows_for`]) of the stages that have
//! one, [`BASELINED`]. Baseline A has no harmonic detector row: the array's
//! side includes the detector and Baseline A's does not, so every ratio
//! is conservative against the array [I]. CRC-32 has two Baseline A rows
//! (`crc32`, `crc32_table`), so each row carries two Baseline A sums.
//! Every row carries its set's label ([`Prices::label`]): CALIBRATED at
//! 10 MHz, UNCALIBRATED at 1 MHz (#23's gate state at each pick).
//!
//! **Continuous vs burst.** The four stages' tank over one grid period at
//! [`GRID_HZ`] [I] is [`apps_tank::profile`]: the #18 reference bank on
//! the stages' real tank traces, every run back to back, continuous (a
//! LOWER BOUND) vs burst (an UPPER BOUND) (see [`crate::apps_tank`]).

use std::fmt::Write;

use recant_energy::calibrate::Pair;
use recant_spice::tank_schema::PHASES;

use recant_workloads::harmonic::IEEE519;

use crate::apps_grid_harmonic::{
    self as harmonic, CLASS, Detector, FUNDAMENTAL_BIN, HARMONIC_DETECTOR, HARMONICS, Verdict,
};
use crate::apps_orbital::mid_eta;
use crate::apps_tank::{self, STARTUP_TAUS, TankProfile, pair};
use crate::apps_vib::{price, sum};
use crate::baseline::{self, Baseline};
use crate::cases::Case;
use crate::kernels::Run;
use crate::ledger::Mode;
use crate::prices::Prices;

/// The stages of one grid cycle in the order they run: the report kernels
/// by [`Case::name`] and the harmonic detector.
pub const GRID_KERNELS: [&str; 4] = ["Q15 FFT", HARMONIC_DETECTOR, "ChaCha20", "CRC-32"];

/// The stages with a Baseline A row, in [`GRID_KERNELS`] order.
pub const BASELINED: [&str; 3] = ["Q15 FFT", "ChaCha20", "CRC-32"];

/// The grid frequency, Hz [I].
pub const GRID_HZ: f64 = 50.0;

/// One Baseline A sum of a grid cycle.
#[derive(Clone, Debug, PartialEq)]
pub struct GridBaseline {
    /// The Baseline A workloads summed, in [`BASELINED`] order.
    pub workloads: Vec<&'static str>,
    /// Their energy per grid cycle, J.
    pub energy_j: f64,
    /// The array's energy over Baseline A's (low..high).
    pub ratio: Pair,
}

/// One grid cycle at one pick, η and mode.
#[derive(Clone, Debug, PartialEq)]
pub struct GridRow {
    /// The stage-2 set.
    pub set: String,
    /// Its label.
    pub label: String,
    /// The ledger mode.
    pub mode: Mode,
    /// The η.
    pub eta: f64,
    /// Each stage's ledger total, J (low..high), in [`GRID_KERNELS`] order.
    pub parts: Vec<(&'static str, Pair)>,
    /// Their sum, J (low..high).
    pub energy_j: Pair,
    /// The array cycles of the grid cycle's runs.
    pub cycles: u64,
    /// The array cycles of the harmonic detector's two runs.
    pub detector_cycles: u64,
    /// Every Baseline A sum (one per CRC-32 row).
    pub baseline: Vec<GridBaseline>,
}

/// One grid cycle's runs: the report kernels of `cases` and the priced
/// harmonic detector ([`harmonic::priced`]).
#[derive(Clone, Debug)]
pub struct GridRuns {
    /// The report kernels of [`BASELINED`], in that order.
    pub cases: Vec<Case>,
    /// The harmonic detector.
    pub detector: Detector,
}

impl GridRuns {
    /// The runs of `cases` (module docs), or why one is refused.
    pub fn of(cases: &[Case]) -> Result<GridRuns, String> {
        let cs = BASELINED
            .iter()
            .map(|n| {
                let c = cases.iter().find(|c| c.name == *n);
                let c = c.ok_or_else(|| format!("no {n} case"))?;
                match c.matches_golden {
                    true => Ok(c.clone()),
                    false => Err(format!("{n} differs from its golden output")),
                }
            })
            .collect::<Result<Vec<_>, String>>()?;
        Ok(GridRuns {
            detector: harmonic::priced(cases)?,
            cases: cs,
        })
    }

    /// Every run, named by its stage, in the order they run.
    pub fn runs(&self) -> Vec<(&'static str, &Run)> {
        let case = |n: &str| {
            let c = self
                .cases
                .iter()
                .find(|c| c.name == n)
                .expect("a BASELINED case");
            (c.name, &c.run)
        };
        let mut out = vec![case(BASELINED[0])];
        out.extend(self.detector.named());
        out.extend(BASELINED[1..].iter().map(|n| case(n)));
        out
    }
}

/// Every Baseline A sum of a grid cycle: one per combination of the
/// [`BASELINED`] stages' Baseline A rows.
pub fn baseline_sums() -> Result<Vec<(Vec<&'static str>, f64)>, String> {
    let mut sums = vec![(Vec::new(), 0.0)];
    for n in BASELINED {
        let rows: Vec<Baseline> = baseline::rows_for(n)?;
        if rows.is_empty() {
            return Err(format!("{n}: no Baseline A row"));
        }
        let mut next = Vec::new();
        for (w, e) in &sums {
            for b in &rows {
                let mut w = w.clone();
                w.push(b.workload);
                next.push((w, e + b.energy));
            }
        }
        sums = next;
    }
    Ok(sums)
}

/// The grid rows: every pick of `prices`, every η of its set, both modes.
pub fn rows(cases: &[Case], prices: &[Prices]) -> Result<Vec<GridRow>, String> {
    let g = GridRuns::of(cases)?;
    let runs = g.runs();
    let sums = baseline_sums()?;
    let cycles = runs.iter().map(|r| r.1.engine.counters().cycles).sum();
    let mut out = Vec::new();
    for p in prices {
        for mode in Mode::ALL {
            for &eta in p.etas() {
                let parts = price(&runs, &GRID_KERNELS, p, eta, mode);
                let e = sum(&parts);
                let baseline = sums
                    .iter()
                    .map(|(w, a)| GridBaseline {
                        workloads: w.clone(),
                        energy_j: *a,
                        ratio: (e.0 / a, e.1 / a),
                    })
                    .collect();
                out.push(GridRow {
                    set: p.name.clone(),
                    label: p.label(),
                    mode,
                    eta,
                    parts,
                    energy_j: e,
                    cycles,
                    detector_cycles: g.detector.cycles(),
                    baseline,
                });
            }
        }
    }
    Ok(out)
}

/// The tank profiles: every pick of `prices`, both modes (module docs).
pub fn tank(cases: &[Case], prices: &[Prices]) -> Result<Vec<TankProfile>, String> {
    let g = GridRuns::of(cases)?;
    let runs = g.runs();
    let cfgs: Vec<_> = runs.iter().map(|r| r.1.engine.array().config()).collect();
    let mut out = Vec::new();
    for p in prices {
        for mode in Mode::ALL {
            let eta = mid_eta(p);
            let e = sum(&price(&runs, &GRID_KERNELS, p, eta, mode));
            out.push(apps_tank::profile(&cfgs, p, mode, GRID_HZ, eta, e)?);
        }
    }
    Ok(out)
}

/// App 1's markdown section: the ledger table per set, the detector's
/// test-waveform verdicts `vs`, then the tank.
pub fn markdown(rows: &[GridRow], tank: &[TankProfile], vs: &[Verdict]) -> String {
    let lim = &IEEE519[CLASS];
    let cycles = rows.first().map_or(0, |r| r.detector_cycles);
    let mut s = format!(
        "## App 1: grid_phasor_monitor (#45)\n\nOne grid cycle = {} once each, priced by the ledger at every η of the set; Baseline A = the exact sum of the matching Baseline A rows of {} (one sum per CRC-32 row). Ratio = the array's energy over Baseline A's. Harmonic detector: IEEE 519-2014 Table 1 on the FFT stage's own array output (Baseline A's FFT input; the runs are straight-line, so their price does not depend on the data), harmonics 1..={HARMONICS} of bin {FUNDAMENTAL_BIN} [I] (THD to the {HARMONICS}th, not the 50th: at most the standard's), class {} [I] (den·P > num·P_1 in exact 64-bit integers: individual {}/{}, THD {}/{}): one run of {HARMONICS} power lanes (re² + im²) and one decision lane, each bit-exact with `recant_workloads::harmonic::detect`, reversible and clean ({cycles} cycles). Baseline A has no harmonic detector row: the grid cycle includes the detector and Baseline A's sum does not, so every ratio is conservative against the array [I].\n",
        GRID_KERNELS.join(" + "),
        BASELINED.join(" + "),
        lim.class,
        lim.individual.num,
        lim.individual.den,
        lim.thd.num,
        lim.thd.den,
    );
    let mut set = String::new();
    for r in rows {
        if r.set != set {
            set.clone_from(&r.set);
            let _ = writeln!(
                s,
                "\n### {} ({})\n\n| Mode | η | {} | Grid cycle (nJ) | Baseline A | Baseline A (nJ) | Ratio |\n{}|",
                r.set,
                r.label,
                GRID_KERNELS.map(|k| format!("{k} (nJ)")).join(" | "),
                "|---".repeat(GRID_KERNELS.len() + 6)
            );
        }
        let parts: Vec<String> = r.parts.iter().map(|x| pair(x.1, 1e9, 3)).collect();
        for b in &r.baseline {
            let _ = writeln!(
                s,
                "| {} | {} | {} | {} | `{}` | {:.3} | {} |",
                r.mode.name(),
                r.eta,
                parts.join(" | "),
                pair(r.energy_j, 1e9, 3),
                b.workloads.join(" + "),
                b.energy_j * 1e9,
                pair(b.ratio, 1.0, 4)
            );
        }
    }
    let _ = writeln!(
        s,
        "\n### Harmonic detector on the test waveforms\n\nEach `harmonic::TEST_WAVEFORMS` grid cycle (64 samples from the FFT's own cosine table; harmonics in % of a 0.8 full-scale fundamental) through the array's FFT (equal to `fft_q15`) and the detector's two runs at the first two classes, every flags word equal to the golden one (bit 0 the THD trip, bit h harmonic h's). THD (%) = 100·√(P_H/P_1), for reading only: the detector compares integers.\n"
    );
    harmonic::table(&mut s, vs);
    let _ = writeln!(
        s,
        "\n### Continuous vs burst, one grid period at {GRID_HZ} Hz [I]\n\nAssumed: the four stages' runs (the FFT, the detector's two lane runs, ChaCha20, CRC-32) back to back on one tank, configuration load not priced [I]. Tank: one #18 reference bank per rail, {PHASES} rails (`recant_spice::bank::Design::new`, equal Q), trimmed for the burst's mean data load and ballast; stored energy, motional loss per cycle and the slowest harmonic's envelope τ from its steady state. Continuous = idle cycles × the banks' loss per cycle, a LOWER BOUND; burst = stored (drained, none recovered) + the {STARTUP_TAUS}-τ ring-up [I] cycles × the loss per cycle, an UPPER BOUND. Both bounds are of the banks' own loss; the rails' resistive loss in idle and ring-up cycles, the idle ballast and the array's idle energy are not priced in either. Both add the burst's ballast enables.\n"
    );
    apps_tank::table(&mut s, tank);
    s
}
