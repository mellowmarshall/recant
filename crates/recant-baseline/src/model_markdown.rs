//! The instruction-level model's tables (#135): the fit, its held-out
//! errors, and every workload of the suite with its energy, measured at
//! gate level or modeled.

use crate::design::Gating;
use crate::mix::{CLASSES, Class, Mix};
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
    /// Leave-one-workload-out.
    held: Vec<HeldOut>,
    /// Leave-one-group-out ([`model::GROUPS`]).
    grouped: Vec<HeldOut>,
}

fn fit_all(samples: Vec<Sample>) -> Result<Fitted, String> {
    Ok(Fitted {
        fit: Fit::new(&samples)?,
        held: model::leave_one_out(&samples)?,
        grouped: model::leave_group_out(&samples)?,
        samples,
    })
}

/// Fit the model of `s` and validate it both ways: `None` when no design
/// has gate-level runs, else the error that stopped it, if any. The
/// summary's checks fail on such an error ([`Summary::failures`]).
pub fn model_error(s: &Summary) -> Option<String> {
    let d = model_design(s)?;
    let samples = samples(s, d);
    if samples.is_empty() {
        return None;
    }
    fit_all(samples).err()
}

/// "mean |error| a %, largest b %" of held-out predictions.
fn errors(held: &[HeldOut]) -> String {
    let (mean, max) = model::error_summary(held);
    format!(
        "mean |error| {:.1} %, largest {:.1} %",
        mean * 100.0,
        max * 100.0
    )
}

impl Summary {
    /// The model's sections, or a line saying why there is none.
    pub(crate) fn model_sections(&self, s: &mut String) {
        let Some(d) = model_design(self) else {
            return;
        };
        let m = match fit_all(samples(self, d)) {
            Ok(m) => m,
            Err(e) => {
                let _ = writeln!(s, "## Instruction-level model\n\nNo model: {e}.\n");
                return;
            }
        };
        let groups: Vec<String> = model::GROUPS.iter().map(|g| g.join("/")).collect();
        let _ = writeln!(
            s,
            "## Instruction-level model ({}, timed gate-level activity)\n\nE = Σ e_class · n_class + e_cycle · cycles, fitted to the {} measured workloads by non-negative least squares on relative error. Held-out error of the measured workloads, each predicted by the fit to all the others: {}. With related workloads held out together ({}): {}. These are statistics of the measured workloads, not bounds on the modeled ones.\n\n| term | energy (pJ) |\n|---|---|",
            d.gating.name(),
            m.samples.len(),
            errors(&m.held),
            groups.join("; "),
            errors(&m.grouped),
        );
        for (t, c) in model::terms().iter().zip(&m.fit.coef) {
            let _ = writeln!(s, "| {t} | {:.3} |", c * 1e12);
        }
        let zero: Vec<&str> = model::terms()
            .into_iter()
            .zip(&m.fit.coef)
            .filter(|&(_, &c)| c == 0.0)
            .map(|(t, _)| t)
            .collect();
        let divides: u64 = m.samples.iter().map(|x| x.mix.get(Class::Div)).sum();
        let _ = writeln!(
            s,
            "\nOnly the totals are validated. The coefficients are not separately identifiable: {} runs for {} terms, and the class counts are nearly proportional to the cycles (each class has a near-fixed CPI). Non-negative least squares left {zero:?} at 0, and the divide term rests on {divides} divide instructions over all measured runs.",
            m.samples.len(),
            model::terms().len(),
        );
        self.suite_table(s, d, &m);
        self.mix_table(s);
    }

    /// Every workload: measured at gate level or modeled.
    fn suite_table(&self, s: &mut String, d: &DesignSummary, m: &Fitted) {
        let _ = writeln!(
            s,
            "\n## Every workload ({})\n\n| workload | figure | cycles | retired | CPI | energy/run (nJ) | energy/instr (pJ) | α_CMOS | held-out error (one out; group out), mix range, or model vs sampled |\n|---|---|---|---|---|---|---|---|---|",
            d.gating.name()
        );
        for (w, rtl) in &self.rtl {
            let measured = d
                .runs
                .iter()
                .find(|r| r.workload == *w)
                .and_then(|r| r.get("sdf"));
            let sampled = d
                .sampled
                .iter()
                .find(|x| x.workload == *w)
                .and_then(|x| x.estimate.as_ref());
            let (label, energy, alpha, err) = match (measured, sampled) {
                (None, Some(e)) => {
                    let mix = Mix::of(&rtl.insns);
                    let err = m.fit.predict(&mix, rtl.cycles).map_or("-".into(), |p| {
                        format!(
                            "model {:.3} nJ, {:+.1} %",
                            p * 1e9,
                            (p / e.energy() - 1.0) * 100.0
                        )
                    });
                    (
                        "sampled",
                        Some(e.energy()),
                        format!("{:.5}", e.alpha()),
                        err,
                    )
                }
                (measured, _) => match measured {
                    Some(r) => {
                        let pct = |h: &[HeldOut]| {
                            h.iter()
                                .find(|h| h.workload == *w)
                                .map_or("-".into(), |h| format!("{:+.1} %", h.error() * 100.0))
                        };
                        (
                            "measured",
                            Some(r.run.energy()),
                            format!("{:.5}", r.run.alpha()),
                            format!("{}; {}", pct(&m.held), pct(&m.grouped)),
                        )
                    }
                    None => {
                        let mix = Mix::of(&rtl.insns);
                        let out = model::out_of_range(&m.samples, &mix);
                        let e = if out.is_empty() {
                            "within the measured mix range".to_string()
                        } else {
                            let parts: Vec<String> = out
                                .iter()
                                .map(|o| {
                                    format!(
                                        "{} {:.1} % (measured {:.1}–{:.1} %)",
                                        o.class,
                                        o.share * 100.0,
                                        o.range.0 * 100.0,
                                        o.range.1 * 100.0
                                    )
                                })
                                .collect();
                            format!("EXTRAPOLATED: {}", parts.join(", "))
                        };
                        ("modeled", m.fit.predict(&mix, rtl.cycles), "-".into(), e)
                    }
                },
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
