use crate::bank_burst::Bench;
use crate::bank_load_trace::{LoadCircuit, LoadTrace};
use crate::bank_sustainer::{EDGE, Run, SusBench, Topology};
use crate::bank_sustainer_trace::{SusTrace, run_deck};
use crate::deck::Tools;
use std::fmt::Write as _;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
#[doc = "Series-resonance offsets in ppm for harmonics 1, 3, 5, 7 and 9."]
pub struct Detuning(#[doc = "Offsets in harmonic order."] pub [f64; 5]);

impl Detuning {
    #[doc = "Shift each motional inductance, preserve Q and set the target-conditioned initial state."]
    pub fn apply(self, bench: &Bench, sustainer: &mut SusBench) -> Result<(), String> {
        if bench.d.res.len() != self.0.len()
            || !bench.d.res.iter().map(|r| r.k).eq([1, 3, 5, 7, 9])
            || self.0.iter().any(|&x| !x.is_finite() || x <= -1e6)
        {
            return Err("detuning requires five valid offsets for harmonics 1, 3, 5, 7, 9".into());
        }
        sustainer.bank = SusBench::held_design(bench, bench.d.shifted_by(|k| self.0[k / 2]));
        sustainer.ppm = self.0.iter().sum::<f64>() / self.0.len() as f64;
        Ok(())
    }

    #[doc = "RMS of the five offsets, in ppm."]
    pub fn rms(self) -> f64 {
        (self.0.iter().map(|x| x * x).sum::<f64>() / self.0.len() as f64).sqrt()
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
#[doc = "Seeded cycle-phase jitter of the two ZVS clamp pulses."]
pub struct Jitter {
    #[doc = "RMS edge displacement, in seconds."]
    pub rms_s: f64,
    #[doc = "Seed of the deterministic uniform generator."]
    pub seed: u64,
}

impl Jitter {
    #[doc = "Generate centered, RMS-normalized edge displacements for a span."]
    pub fn offsets(self, span: usize) -> Result<Vec<f64>, String> {
        if !self.rms_s.is_finite() || self.rms_s < 0.0 || span < 2 {
            return Err("jitter requires a finite nonnegative RMS and at least two cycles".into());
        }
        let mut seed = self.seed;
        let mut offsets: Vec<f64> = (0..span)
            .map(|_| {
                seed = seed
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695_040_888_963_407);
                (seed >> 32) as f64 / (1u64 << 32) as f64
            })
            .collect();
        let mean = offsets.iter().sum::<f64>() / span as f64;
        let rms = (offsets.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / span as f64).sqrt();
        if rms == 0.0 {
            return Err("jitter sequence has no variance".into());
        }
        offsets
            .iter_mut()
            .for_each(|x| *x = (*x - mean) / rms * self.rms_s);
        Ok(offsets)
    }

    fn gates(self, s: &SusBench, run: Run) -> Result<Option<[String; 2]>, String> {
        if self.rms_s == 0.0 {
            return Ok(None);
        }
        let windows = s.windows();
        let (Topology::Zvs(_), [window]) = (s.topology, windows.as_slice()) else {
            return Err("jitter requires a ZVS driver with a single gate window".into());
        };
        if run.start() == 0 {
            return Err("jitter requires one lead-in cycle".into());
        }
        let offsets = self.offsets(run.span)?;
        let t = s.period();
        let gate = |name: &str,
                    shift: f64,
                    lead: usize,
                    off: f64,
                    on: f64|
         -> Result<String, String> {
            let (td, width) = s.pulse_timing(*window, shift);
            let start = (run.start() - lead) as f64 * t + td;
            let handoff = start - 0.25 * t;
            let mut points = vec![(handoff, off)];
            for (j, offset) in offsets.iter().copied().chain([0.0]).enumerate() {
                let a = start + j as f64 * t + offset;
                let b = a + EDGE + width;
                points.extend([(a, off), (a + EDGE, on), (b, on), (b + EDGE, off)]);
            }
            if points.windows(2).any(|w| w[0].0 >= w[1].0) {
                return Err("jitter overlaps consecutive gate transitions".into());
            }
            let source = pwl(&format!("Vj{name} {name}jit 0"), &points);
            Ok(format!(
                "{source}Bj{name} {name}x 0 V=ternary_fcn(time<{handoff:e},v({name}base),v({name}jit))\n"
            ))
        };
        let vdd = s.vdd();
        Ok(Some([
            gate("gp", 0.0, 1, vdd, 0.0)?,
            gate("gn", 0.5, 0, 0.0, vdd)?,
        ]))
    }
}

pub(crate) fn pwl(source: &str, points: &[(f64, f64)]) -> String {
    let mut s = format!("{source} PWL(\n");
    for &(time, value) in points {
        let _ = writeln!(s, "+ {time:e} {value:e}");
    }
    s.push_str("+)\n");
    s
}

#[derive(Default)]
pub(crate) struct Circuit {
    pub(crate) gates: Option<[String; 2]>,
    pub(crate) load: Option<LoadCircuit>,
}

#[derive(Debug, Clone, Default, PartialEq)]
#[doc = "Transient perturbations of the real-sustainer deck."]
pub struct Stimulus {
    #[doc = "Reference phase jitter. A zero RMS keeps the ordinary gate pulses."]
    pub jitter: Jitter,
    #[doc = "Activity trace. An absent or zero-amplitude trace keeps the nominal load."]
    pub load: Option<LoadTrace>,
}

impl Stimulus {
    #[doc = "Run the perturbed deck and read the measured window from ngspice."]
    pub fn measure(
        &self,
        s: &SusBench,
        tools: &Tools,
        run: Run,
    ) -> Result<crate::bank_drift_summary::Trace, String> {
        if run.span == 0 || run.steps == 0 || run.cycles <= run.span {
            return Err("a measurement span, a lead-in cycle and time steps are required".into());
        }
        let circuit = Circuit {
            gates: self.jitter.gates(s, run)?,
            load: self
                .load
                .as_ref()
                .map(|l| l.circuit(s, run))
                .transpose()?
                .flatten(),
        };
        let table = run_deck(&s.deck_with(tools, run, &circuit))?;
        let trace = SusTrace::read(&table, s, run)?;
        let switched = circuit
            .load
            .map(|c| c.read(&table, trace.v.len()))
            .transpose()?;
        Ok(crate::bank_drift_summary::Trace { trace, switched })
    }
}
