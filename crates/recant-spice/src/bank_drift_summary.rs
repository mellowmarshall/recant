use crate::bank::Cx;
use crate::bank_load_trace::SwitchedLoad;
use crate::bank_sustainer::{SAMPLES, SusBench};
use crate::bank_sustainer_summary::Point;
use crate::bank_sustainer_trace::SusTrace;
use std::f64::consts::TAU;

#[derive(Debug, Clone, PartialEq)]
#[doc = "Sustainer measurements with any switched load capacitor state and switch heat."]
pub struct Trace {
    #[doc = "Samples shared with the stationary sustainer bench."]
    pub trace: SusTrace,
    pub(crate) switched: Option<SwitchedLoad>,
}

#[derive(Debug, Clone, PartialEq)]
#[doc = "Mean energies per cycle and sampled rail statistics for the reported window."]
pub struct Report {
    #[doc = "Energy balance and efficiencies on the nominal reference capacitance basis."]
    pub point: Point,
    #[doc = "Largest inward excursion from either supply rail on its flat, in volts."]
    pub peak_droop: f64,
    #[doc = "Largest excursion beyond either supply rail, in volts."]
    pub peak_overshoot: f64,
    #[doc = "Peak absolute load-node voltage sampled at low-flat centers, in volts."]
    pub peak_low_center: f64,
    #[doc = "Heat in the added load switches, in joules per cycle. Included in the load loss."]
    pub switch_loss: f64,
    #[doc = "Peak switch heat in joules, integrated across the samples bracketing each load transition."]
    pub peak_edge_heat: f64,
    #[doc = "Coherent rail phasor divided by target phasor for each driven harmonic."]
    pub harmonics: Vec<(usize, Cx)>,
}

impl Trace {
    #[doc = "Report over the last requested cycles of the trace."]
    pub fn report(&self, s: &SusBench, cycles: usize) -> Report {
        let n = self.trace.v.len() - 1;
        let a = n - cycles * SAMPLES;
        let volts = &self.trace.v[a..n];
        let (switch_loss, stored) = self.switched.as_ref().map_or((0.0, 0.0), |l| {
            let correction = |j| l.stored_correction(j, self.trace.vl[j]);
            (l.loss(a, n), correction(n) - correction(a))
        });
        let mut window = self.trace.window_with(s, cycles, switch_loss, stored);
        let d = &s.bank.d;
        let phase = |j| TAU * (j % SAMPLES) as f64 / SAMPLES as f64;
        let mut error = 0.0;
        let mut droop: f64 = 0.0;
        let mut overshoot: f64 = 0.0;
        for (j, &v) in volts.iter().enumerate() {
            let th = phase(j);
            error += (v - d.target_at(th)).powi(2);
            let near_high = th.min(TAU - th);
            if near_high <= s.flat() {
                droop = droop.max(s.vdd() - v);
            }
            if near_high >= TAU / 2.0 - s.flat() {
                droop = droop.max(v);
            }
            overshoot = overshoot.max(v - s.vdd()).max(-v);
        }
        window.rail_vs_target = (error / volts.len() as f64).sqrt();
        let harmonics = d
            .bank
            .harmonics()
            .map(|k| {
                let v = volts
                    .iter()
                    .enumerate()
                    .fold(Cx::default(), |sum, (j, &v)| {
                        sum + Cx::polar(2.0 * v / volts.len() as f64, -(k as f64) * phase(j))
                    });
                (k, v / d.target(k))
            })
            .collect();
        Report {
            point: Point::of(s, window),
            peak_droop: droop,
            peak_overshoot: overshoot,
            peak_low_center: self.trace.vl[a + SAMPLES / 2..n]
                .iter()
                .step_by(SAMPLES)
                .map(|v| v.abs())
                .fold(0.0, f64::max),
            switch_loss: switch_loss / cycles as f64,
            peak_edge_heat: self
                .switched
                .as_ref()
                .map_or(0.0, |load| load.peak_edge_heat(a, n)),
            harmonics,
        }
    }
}
