//! The instruction-level energy model (#135): the energy of a run as a
//! sum over its retired instructions by class ([`crate::mix`]) plus a
//! cost per clock cycle,
//!
//! ```text
//! E = Σ_c e_c · n_c + e_cycle · cycles
//! ```
//!
//! fitted to the timed gate-level runs of one design and applied to the
//! workloads too long for gate-level simulation. The method is fixed
//! before any result is seen:
//!
//! - the fit is non-negative least squares (Lawson and Hanson, "Solving
//!   Least Squares Problems", 1974, chapter 23), since no class can have
//!   a negative energy;
//! - each run's equation is divided by its measured energy, so the fit
//!   minimizes the sum of squared relative errors and every workload
//!   weighs the same, whatever its length;
//! - it is validated by leave-one-workload-out: each measured workload is
//!   predicted by the fit to all the others, and that held-out error is
//!   the error reported; nothing is tuned to it.
//!
//! `other` instructions get no term: a modeled workload that retires any
//! cannot be predicted. A class that no measured run uses gets no energy
//! from the fit. A modeled workload with a class share outside the range of
//! the measured ones is flagged ([`out_of_range`]): its prediction
//! extrapolates, and the held-out error, which is a measured statistic and
//! not a bound, does not cover it. A second validation holds out related
//! workloads together ([`leave_group_out`], [`GROUPS`]).

use crate::mix::{CLASSES, Class, Mix};

/// One gate-level run: its mix, cycles and measured energy (joules).
#[derive(Clone, Debug, PartialEq)]
pub struct Sample {
    /// The workload (index of `suite::NAMES`).
    pub workload: usize,
    /// The retired instructions by class (from the RTL run).
    pub mix: Mix,
    /// The clock cycles.
    pub cycles: u64,
    /// The measured energy of the run, joules.
    pub energy: f64,
}

/// The model's terms: every class but `other`, then the cycle.
pub fn terms() -> Vec<&'static str> {
    fitted_classes().map(Class::name).chain(["cycle"]).collect()
}

fn fitted_classes() -> impl Iterator<Item = Class> {
    CLASSES.into_iter().filter(|&c| c != Class::Other)
}

/// The model's inputs for a run: the count of each term ([`terms`]).
fn features(mix: &Mix, cycles: u64) -> Vec<f64> {
    fitted_classes()
        .map(|c| mix.get(c) as f64)
        .chain([cycles as f64])
        .collect()
}

/// A fitted model: joules per instruction of each class, then per cycle
/// (the order of [`terms`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Fit {
    /// The coefficients, joules, all at least 0.
    pub coef: Vec<f64>,
}

impl Fit {
    /// The non-negative least-squares fit of relative errors to `samples`.
    pub fn new(samples: &[Sample]) -> Result<Self, String> {
        if samples.is_empty() {
            return Err("no runs to fit".into());
        }
        if let Some(s) = samples.iter().find(|s| s.mix.get(Class::Other) != 0) {
            return Err(format!(
                "workload {} retired other instructions",
                s.workload
            ));
        }
        let rows: Vec<Vec<f64>> = samples
            .iter()
            .map(|s| {
                features(&s.mix, s.cycles)
                    .iter()
                    .map(|x| x / s.energy)
                    .collect()
            })
            .collect();
        // each column scaled to unit length, for the solver's conditioning
        let n = terms().len();
        let scale: Vec<f64> = (0..n)
            .map(|j| rows.iter().map(|r| r[j] * r[j]).sum::<f64>().sqrt())
            .map(|s| if s > 0.0 { s } else { 1.0 })
            .collect();
        let a: Vec<Vec<f64>> = rows
            .iter()
            .map(|r| r.iter().zip(&scale).map(|(x, s)| x / s).collect())
            .collect();
        let x = crate::nnls::solve(&a, &vec![1.0; samples.len()])?;
        Ok(Fit {
            coef: x.iter().zip(&scale).map(|(x, s)| x / s).collect(),
        })
    }

    /// The modeled energy of a run, joules; `None` if it retired `other`
    /// instructions, which the model has no term for.
    pub fn predict(&self, mix: &Mix, cycles: u64) -> Option<f64> {
        (mix.get(Class::Other) == 0).then(|| {
            features(mix, cycles)
                .iter()
                .zip(&self.coef)
                .map(|(x, c)| x * c)
                .sum()
        })
    }
}

/// A class whose share of a run's retired instructions lies outside the
/// range of shares over the fit's runs: the class, the run's share and
/// the fit's lowest and highest share (fractions).
#[derive(Clone, Debug, PartialEq)]
pub struct OutOfRange {
    /// The class's name ([`Class::name`]).
    pub class: &'static str,
    /// Its share in the run.
    pub share: f64,
    /// The lowest and highest share over the fit's runs.
    pub range: (f64, f64),
}

/// The classes of `mix` whose share is outside the range of `samples`: a
/// prediction for this run extrapolates in that class, which the held-out
/// error does not cover (a class no measured run uses has the range
/// (0, 0), so any use of it is out of range).
pub fn out_of_range(samples: &[Sample], mix: &Mix) -> Vec<OutOfRange> {
    let share = |m: &Mix, c: Class| m.get(c) as f64 / m.total().max(1) as f64;
    fitted_classes()
        .filter_map(|c| {
            let shares = samples.iter().map(|s| share(&s.mix, c));
            let lo = shares.clone().fold(f64::INFINITY, f64::min);
            let hi = shares.fold(f64::NEG_INFINITY, f64::max);
            let x = share(mix, c);
            (x < lo || x > hi).then_some(OutOfRange {
                class: c.name(),
                share: x,
                range: (lo, hi),
            })
        })
        .collect()
}

/// Related workloads (names of `suite::NAMES`), held out together in the
/// grouped validation ([`leave_out`]): kernels that share code or mix, so
/// that one does not predict the other. The one definition of the groups.
pub const GROUPS: [&[&str]; 3] = [
    &["chacha20", "poly1305", "aead"],
    &["wavelet_d4", "wavelet_haar"],
    &["fft", "xcorr"],
];

/// The group of workload `name` ([`GROUPS`]), or `None` if it has none.
pub fn group_of(name: &str) -> Option<usize> {
    GROUPS.iter().position(|g| g.contains(&name))
}

/// One held-out prediction: the workload, its measured energy and the
/// energy the fit to every other workload predicts (joules).
#[derive(Clone, Debug, PartialEq)]
pub struct HeldOut {
    /// The workload (index of `suite::NAMES`).
    pub workload: usize,
    /// Measured, joules.
    pub measured: f64,
    /// Predicted without this workload, joules.
    pub predicted: f64,
}

impl HeldOut {
    /// The relative error of the prediction.
    pub fn error(&self) -> f64 {
        self.predicted / self.measured - 1.0
    }
}

/// Each sample predicted by the fit to the samples it is not `related`
/// to (`related(a, b)` on workload indices; it must hold for a = b).
/// Leave-one-workload-out is `related = (a == b)`.
pub fn leave_out(
    samples: &[Sample],
    related: impl Fn(usize, usize) -> bool,
) -> Result<Vec<HeldOut>, String> {
    let mut out = Vec::new();
    for s in samples {
        let rest: Vec<Sample> = samples
            .iter()
            .filter(|o| !related(s.workload, o.workload))
            .cloned()
            .collect();
        let fit = Fit::new(&rest)?;
        out.push(HeldOut {
            workload: s.workload,
            measured: s.energy,
            predicted: fit.predict(&s.mix, s.cycles).ok_or("other instructions")?,
        });
    }
    Ok(out)
}

/// Leave-one-workload-out: each sample predicted by the fit to the others.
pub fn leave_one_out(samples: &[Sample]) -> Result<Vec<HeldOut>, String> {
    leave_out(samples, |a, b| a == b)
}

/// Leave-one-group-out: each sample predicted by the fit to the samples
/// outside its group of [`GROUPS`] (alone if it has none).
pub fn leave_group_out(samples: &[Sample]) -> Result<Vec<HeldOut>, String> {
    let group = |w: usize| group_of(crate::suite::NAMES[w]);
    leave_out(samples, |a, b| {
        a == b || group(a).is_some_and(|g| group(b) == Some(g))
    })
}

/// The mean and the largest absolute held-out relative error.
pub fn error_summary(held: &[HeldOut]) -> (f64, f64) {
    let abs: Vec<f64> = held.iter().map(|h| h.error().abs()).collect();
    let mean = abs.iter().sum::<f64>() / abs.len().max(1) as f64;
    (mean, abs.iter().copied().fold(0.0, f64::max))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mix(alu: u64, load: u64) -> Mix {
        let mut m = Mix::default();
        m.0[CLASSES.iter().position(|&c| c == Class::Alu).unwrap()] = alu;
        m.0[CLASSES.iter().position(|&c| c == Class::Load).unwrap()] = load;
        m
    }

    #[test]
    fn exact_data_gives_back_its_coefficients() {
        // energies made from chosen costs (2 pJ per alu op, 5 pJ per load,
        // 1 pJ per cycle): the fit must return them and predict exactly
        let e = |alu: u64, load: u64, cyc: u64| {
            (2.0 * alu as f64 + 5.0 * load as f64 + cyc as f64) * 1e-12
        };
        let runs = [(100, 10, 300), (50, 40, 400), (10, 5, 100), (70, 70, 900)];
        let samples: Vec<Sample> = runs
            .iter()
            .enumerate()
            .map(|(w, &(a, l, c))| Sample {
                workload: w,
                mix: mix(a, l),
                cycles: c,
                energy: e(a, l, c),
            })
            .collect();
        let fit = Fit::new(&samples).unwrap();
        let get = |t: &str| fit.coef[terms().iter().position(|&n| n == t).unwrap()];
        assert!((get("alu") - 2e-12).abs() < 1e-18, "{fit:?}");
        assert!((get("load") - 5e-12).abs() < 1e-18, "{fit:?}");
        assert!((get("cycle") - 1e-12).abs() < 1e-18, "{fit:?}");
        let held = leave_one_out(&samples).unwrap();
        assert!(error_summary(&held).1 < 1e-9, "{held:?}");
    }

    #[test]
    fn groups_name_suite_workloads_once() {
        let mut seen = Vec::new();
        for g in GROUPS {
            for n in g {
                assert!(crate::suite::NAMES.contains(n), "{n}");
                assert!(!seen.contains(n), "{n} in two groups");
                seen.push(n);
            }
        }
    }

    #[test]
    fn shares_outside_the_measured_range() {
        let s = |w, alu, load| Sample {
            workload: w,
            mix: mix(alu, load),
            cycles: 1,
            energy: 1.0,
        };
        // loads are 10 % and 50 % of the two runs
        let samples = [s(0, 90, 10), s(1, 50, 50)];
        assert_eq!(out_of_range(&samples, &mix(70, 30)), vec![]);
        let out = out_of_range(&samples, &mix(40, 60));
        let names: Vec<&str> = out.iter().map(|o| o.class).collect();
        assert_eq!(names, ["alu", "load"]);
        assert_eq!(out[1].share, 0.6);
        assert_eq!(out[1].range, (0.1, 0.5));
    }

    #[test]
    fn other_instructions_are_not_modeled() {
        let mut m = mix(1, 1);
        *m.0.last_mut().unwrap() = 1;
        let fit = Fit {
            coef: vec![1.0; terms().len()],
        };
        assert_eq!(fit.predict(&m, 10), None);
        assert_eq!(fit.predict(&mix(1, 1), 10), Some(12.0));
    }
}
