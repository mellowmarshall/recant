//! App 1's harmonic detector (#45): `recant_workloads::harmonic` on the
//! array ([`crate::kernels::harmonic`]), harmonics 1..=[`HARMONICS`] of
//! bin [`FUNDAMENTAL_BIN`] against IEEE 519-2014 Table 1's
//! [`CLASS`] limits.
//!
//! [`run`] maps both of its lane runs ([`crate::apps_lanes::tiles`]): the
//! power run's outputs must equal the golden P_1..=P_H and are the
//! decision run's taps; the decision run's output must equal the golden
//! flags word. Each run must reverse to its initial state with the forward
//! activity, and end with every register but its taps as it started
//! (no dirty temporary; [`clean`]); anything else is refused.
//!
//! [`priced`] runs it on the FFT stage's own array output (Baseline A's
//! FFT input, not a grid waveform; the runs are straight-line, so their
//! activity, and the ledger's price, does not depend on the data).
//! [`verdicts`] runs each `harmonic::TEST_WAVEFORMS` grid cycle through
//! the array's FFT and then the detector at the first two classes.

use std::fmt::Write;

use recant_workloads::fft::{Cq15, fft_q15};
use recant_workloads::harmonic::{self, Detection, IEEE519, Limits, TEST_WAVEFORMS};

use crate::apps_lanes::{self, LaneTile};
use crate::cases::Case;
use crate::cases_baseline::LEN;
use crate::kernels::harmonic::{decide_lane, power_lane};
use crate::kernels::lanes::{Lane, TAPS};
use crate::kernels::{Run, fft};

/// The stage's name in App 1's ledger.
pub const HARMONIC_DETECTOR: &str = "Harmonic detector";

/// The harmonics the detector reads, the fundamental included [I]: the
/// decision lane's taps. IEEE 519 sums THD to the 50th, so this THD is at
/// most the standard's.
pub const HARMONICS: usize = 10;

/// The fundamental's bin [I]: one grid cycle per 64-sample window.
pub const FUNDAMENTAL_BIN: usize = 1;

/// The bus-voltage class of the priced detector, an index of `IEEE519`
/// [I]: a low-voltage grid sensor, V ≤ 1.0 kV (5 % individual, 8 % THD).
pub const CLASS: usize = 0;

/// The FFT stage of App 1, by [`Case::name`].
pub const FFT_KERNEL: &str = "Q15 FFT";

/// The detector's runs on one spectrum, every one checked.
#[derive(Clone, Debug)]
pub struct Detector {
    /// The golden detection, which the array's equals.
    pub detection: Detection,
    /// The power run, then the decision run.
    pub runs: Vec<LaneTile>,
}

impl Detector {
    /// The runs, each named [`HARMONIC_DETECTOR`].
    pub fn named(&self) -> Vec<(&'static str, &Run)> {
        self.runs
            .iter()
            .map(|t| (HARMONIC_DETECTOR, &t.run))
            .collect()
    }

    /// The array cycles of both runs.
    pub fn cycles(&self) -> u64 {
        self.runs
            .iter()
            .map(|t| t.run.engine.counters().cycles)
            .sum()
    }
}

/// Whether `run` ends with every register outside [`TAPS`] as it
/// started, every link latch empty and every input stream drained.
pub fn clean(run: &Run) -> bool {
    let (end, start) = (run.engine.state(), &run.initial);
    let taps: Vec<usize> = TAPS.iter().map(|r| r.index()).collect();
    let regs = end.regs.iter().zip(&start.regs).all(|(e, s)| {
        (0..e.len())
            .filter(|r| !taps.contains(r))
            .all(|r| e[r] == s[r])
    });
    regs && end.latches.iter().flatten().all(Option::is_none)
        && end.inputs.iter().all(|i| i.is_empty())
}

/// The detector on `spectrum` at `lim` (module docs).
pub fn run(spectrum: &[Cq15], lim: &Limits) -> Result<Detector, String> {
    let n = HARMONICS * FUNDAMENTAL_BIN;
    if spectrum.len() < 2 * n {
        return Err(format!("{HARMONIC_DETECTOR}: {} bins", spectrum.len()));
    }
    let golden = harmonic::detect(spectrum, FUNDAMENTAL_BIN, HARMONICS, lim);
    let lanes: Vec<Lane> = (1..=HARMONICS)
        .map(|h| power_lane(spectrum[h * FUNDAMENTAL_BIN]))
        .collect();
    let want: Vec<i32> = golden.powers.iter().map(|&p| p as i32).collect();
    let mut runs = apps_lanes::tiles((HARMONIC_DETECTOR, 0), &lanes, &want)?;
    let powers: Vec<u32> = runs
        .iter()
        .flat_map(|t| t.out.iter().map(|&v| v as u32))
        .collect();
    let lane = decide_lane(&powers, lim).map_err(|e| format!("{HARMONIC_DETECTOR}: {e:?}"))?;
    let flags = [golden.flags() as i32];
    runs.extend(apps_lanes::tiles((HARMONIC_DETECTOR, 1), &[lane], &flags)?);
    if let Some(t) = runs.iter().find(|t| !clean(&t.run)) {
        return Err(format!(
            "{HARMONIC_DETECTOR} run {}: a dirty register",
            t.stage
        ));
    }
    Ok(Detector {
        detection: golden,
        runs,
    })
}

/// The priced detector: on the [`FFT_KERNEL`] case's array output, at
/// [`CLASS`] (module docs).
pub fn priced(cases: &[Case]) -> Result<Detector, String> {
    let c = cases
        .iter()
        .find(|c| c.name == FFT_KERNEL)
        .ok_or_else(|| format!("no {FFT_KERNEL} case"))?;
    if !c.matches_golden {
        return Err(format!("{FFT_KERNEL} differs from its golden output"));
    }
    run(&fft::outputs(&c.run, LEN), &IEEE519[CLASS])
}

/// One test waveform through the array's FFT and the detector.
#[derive(Clone, Debug)]
pub struct Verdict {
    /// The waveform's name.
    pub waveform: &'static str,
    /// The class.
    pub limits: Limits,
    /// The detector.
    pub detector: Detector,
}

/// Every test waveform at the first two classes (module docs), or why
/// one is refused: an FFT that differs from `fft_q15`, a detector run
/// that is not bit-exact, reversible and clean.
pub fn verdicts() -> Result<Vec<Verdict>, String> {
    let mut out = Vec::new();
    for (name, parts) in TEST_WAVEFORMS {
        let x = harmonic::real_input(&harmonic::waveform(parts, LEN));
        let (y, _) = fft::run(&x).map_err(|e| format!("{name}: {e:?}"))?;
        if y != fft_q15(&x) {
            return Err(format!("{name}: the array's FFT differs from fft_q15"));
        }
        for lim in &IEEE519[..2] {
            out.push(Verdict {
                waveform: name,
                limits: *lim,
                detector: run(&y, lim)?,
            });
        }
    }
    Ok(out)
}

/// The harmonics set in `individual`, as `h5, h7`, or `none`.
fn harmonics(individual: u32) -> String {
    let hs: Vec<String> = (2..32)
        .filter(|h| individual >> h & 1 == 1)
        .map(|h| format!("h{h}"))
        .collect();
    match hs.is_empty() {
        true => "none".into(),
        false => hs.join(", "),
    }
}

/// The verdicts' table.
pub fn table(s: &mut String, vs: &[Verdict]) {
    let _ = writeln!(
        s,
        "| Waveform | Class | P_1 | P_H (h = 2..={HARMONICS}) | THD (%) | Over the individual limit | Over the THD limit | Flags |\n|---|---|---|---|---|---|---|---|"
    );
    for v in vs {
        let d = &v.detector.detection;
        let thd = 100.0 * (d.harmonic_power as f64 / f64::from(d.powers[0])).sqrt();
        let _ = writeln!(
            s,
            "| {} | {} | {} | {} | {thd:.3} | {} | {} | `{:#06x}` |",
            v.waveform,
            v.limits.class,
            d.powers[0],
            d.harmonic_power,
            harmonics(d.individual),
            if d.thd { "yes" } else { "no" },
            d.flags()
        );
    }
}
