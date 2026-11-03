//! The instruction-level model's tables (#135): the fit, its held-out
//! errors, and every workload of the suite with its energy, measured at
//! gate level or modeled.

use crate::design::Gating;
use crate::mix::{CLASSES, Mix};
use crate::model::{self, Fit, HeldOut, Sample};
use crate::suite;
use crate::summary::{DesignSummary, Summary};
use std::fmt::Write as _;

/// The design the model is fitted on: the clock-gated one if it ran,
/// else the first.
fn model_design(s: &Summary) -> Option<&DesignSummary> {
    s.designs
        .iter()
        .find(|d| d.gating == Gating::Gated)
        .or(s.designs.first())
}

/// The design's timed gate-level runs as model samples.
pub fn samples(s: &Summary, d: &DesignSummary) -> Vec<Sample> {
    d.runs
        .iter()
        .filter_map(|wr| {
            let r = wr.get("sdf")?;
            let rtl = s.rtl_run(wr.workload)?;
            Some(Sample {
                workload: wr.workload,
                mix: Mix::of(&rtl.insns),
                cycles: rtl.cycles,
                energy: r.run.energy(),
            })
        })
        .collect()
}

/// A model fitted to a design's runs, with its held-out errors.
struct Fitted {
    samples: Vec<Sample>,
    fit: Fit,
    held: Vec<HeldOut>,
    /// The mean and largest absolute held-out relative error.
    mean: f64,
    max: f64,
}

impl Summary {
    /// The model's sections, or a line saying why there is none.
    pub(crate) fn model_sections(&self, s: &mut String) {
        let Some(d) = model_design(self) else {
            return;
        };
        let samples = samples(self, d);
        let fitted = Fit::new(&samples).and_then(|f| Ok((f, model::leave_one_out(&samples)?)));
        let (fit, held) = match fitted {
            Ok(x) => x,
            Err(e) => {
                let _ = writeln!(s, "## Instruction-level model\n\nNo model: {e}.\n");
                return;
            }
        };
        let (mean, max) = model::error_summary(&held);
        let _ = writeln!(
            s,
            "## Instruction-level model ({}, timed gate-level activity)\n\nE = Σ e_class · n_class + e_cycle · cycles, fitted to the {} measured workloads by non-negative least squares on relative error. Held-out error (each workload predicted by the fit to all the others): mean |error| {:.1} %, largest {:.1} %.\n\n| term | energy (pJ) |\n|---|---|",
            d.gating.name(),
            samples.len(),
            mean * 100.0,
            max * 100.0
        );
        for (t, c) in model::terms().iter().zip(&fit.coef) {
            let _ = writeln!(s, "| {t} | {:.3} |", c * 1e12);
        }
        let m = Fitted {
            samples,
            fit,
            held,
            mean,
            max,
        };
        self.suite_table(s, d, &m);
        self.mix_table(s);
    }

    /// Every workload: measured at gate level or modeled.
    fn suite_table(&self, s: &mut String, d: &DesignSummary, m: &Fitted) {
        let _ = writeln!(
            s,
            "\n## Every workload ({})\n\n| workload | figure | cycles | retired | CPI | energy/run (nJ) | energy/instr (pJ) | α_CMOS | held-out error |\n|---|---|---|---|---|---|---|---|---|",
            d.gating.name()
        );
        for (w, rtl) in &self.rtl {
            let measured = d
                .runs
                .iter()
                .find(|r| r.workload == *w)
                .and_then(|r| r.get("sdf"));
            let (label, energy, alpha, err) = match measured {
                Some(r) => {
                    let e = m
                        .held
                        .iter()
                        .find(|h| h.workload == *w)
                        .map_or("-".into(), |h| format!("{:+.1} %", h.error() * 100.0));
                    (
                        "measured",
                        Some(r.run.energy()),
                        format!("{:.5}", r.run.alpha()),
                        e,
                    )
                }
                None => {
                    let mix = Mix::of(&rtl.insns);
                    let mut e = format!(
                        "model: mean {:.1} %, max {:.1} %",
                        m.mean * 100.0,
                        m.max * 100.0
                    );
                    let unseen = model::unseen(&m.samples, &mix, rtl.cycles);
                    if !unseen.is_empty() {
                        e.push_str(&format!(
                            "; EXTRAPOLATED: uses {unseen:?}, which no measured run does"
                        ));
                    }
                    ("modeled", m.fit.predict(&mix, rtl.cycles), "-".into(), e)
                }
            };
            let (run, instr) = energy.map_or(("no model".into(), "-".into()), |e| {
                (
                    format!("{:.3}", e * 1e9),
                    format!("{:.2}", e / rtl.retired as f64 * 1e12),
                )
            });
            let _ = writeln!(
                s,
                "| {} | {label} | {} | {} | {:.2} | {run} | {instr} | {alpha} | {err} |",
                suite::NAMES[*w],
                rtl.cycles,
                rtl.retired,
                rtl.cycles as f64 / rtl.retired as f64,
            );
        }
    }

    /// The instruction mix of every workload, in percent of its retired
    /// instructions.
    fn mix_table(&self, s: &mut String) {
        let names: Vec<&str> = CLASSES.iter().map(|c| c.name()).collect();
        let _ = writeln!(
            s,
            "\n## Instruction mix (RTL, % of retired)\n\n| workload | {} |\n|---|{}",
            names.join(" | "),
            "---|".repeat(names.len())
        );
        for (w, rtl) in &self.rtl {
            let m = Mix::of(&rtl.insns);
            let cols: Vec<String> =
                m.0.iter()
                    .map(|&n| format!("{:.1}", n as f64 / m.total().max(1) as f64 * 100.0))
                    .collect();
            let _ = writeln!(s, "| {} | {} |", suite::NAMES[*w], cols.join(" | "));
        }
        s.push('\n');
    }
}
