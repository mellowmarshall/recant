//! Closed-form breakeven clock recovery efficiency η* (issue #52): the
//! efficiency at which the energy cost model (`crate::estimate`) equals
//! CMOS energy, `E_sys(η*) == E_CMOS` (multiplier `M == 1`).
//!
//! At a fixed parameter corner (all inputs at their low end `lo`, or all
//! at their high end `hi`), the model's system energy ratio is linear and
//! monotone decreasing in η:
//!
//! ```text
//! E_sys(η) / E_CMOS = r_fixed + (1 − η) · r_dyn
//! ```
//!
//! where:
//! - `r_fixed = (Σ_{cmos} n_c·K_c + E_cell · Σ_{rev} n_c·K_c) / N_CMOS` is
//!   the irreducible ratio at perfect recovery (`η = 1`), combining
//!   unrecovered CMOS-priced classes (`burn`, `memory`, `control` in the
//!   shipped sets) and per-step adiabatic cell/leakage dissipation
//!   (`E_cell`);
//! - `r_dyn = (D · Σ_{rev} n_c·K_c) / N_CMOS` is the recoverable dynamic
//!   energy ratio that scales with `(1 − η)`.
//!
//! Solving `r_fixed + (1 − η*) · r_dyn == 1` over `η ∈ [0, 1]` yields
//! three mutually exclusive regimes ([`Breakeven`]):
//! - `r_fixed + r_dyn <= 1`: [`Breakeven::Always`] — already at or below
//!   CMOS energy at `η = 0` (including zero dynamic energy with
//!   `r_fixed <= 1`);
//! - `r_fixed > 1`: [`Breakeven::Never`] — irreducible dissipation exceeds
//!   CMOS energy even at `η = 1` (including leakage/cell-dominated or
//!   burn/control-dominated regimes);
//! - otherwise (`r_fixed <= 1` and `r_fixed + r_dyn > 1`, so `r_dyn > 0`):
//!   [`Breakeven::At`] with `η* = 1 − (1 − r_fixed) / r_dyn ∈ (0, 1]`.

use crate::{Base, Cost, Estimate, Params, Reference, priced_pairs};
use std::fmt;

/// The breakeven clock recovery efficiency η* at one parameter bound.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Breakeven {
    /// `E_sys(0) <= E_CMOS`: no adiabatic recovery is required to match or
    /// beat CMOS.
    Always,
    /// Unique breakeven efficiency `η* ∈ [0, 1]` where `E_sys(η*) == E_CMOS`.
    At(f64),
    /// `E_sys(1) > E_CMOS`: never cheaper than CMOS even at `η = 1`.
    Never,
}

impl Breakeven {
    /// The minimum recovery efficiency η* in `[0, 1]` needed to match CMOS:
    /// `Some(0.0)` for [`Breakeven::Always`], `Some(e)` for
    /// [`Breakeven::At`], and `None` for [`Breakeven::Never`].
    pub fn eta(self) -> Option<f64> {
        match self {
            Breakeven::Always => Some(0.0),
            Breakeven::At(e) => Some(e),
            Breakeven::Never => None,
        }
    }
}

impl fmt::Display for Breakeven {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Breakeven::Always => write!(f, "<=0"),
            Breakeven::At(e) => write!(f, "{e:.4}"),
            Breakeven::Never => write!(f, "never"),
        }
    }
}

/// Breakeven clock recovery efficiency over a parameter set's low–high
/// uncertainty band, for all counted classes and for data classes alone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EtaBreakeven {
    /// Optimistic bound (all inputs at `lo`): lowest η* required.
    pub lo: Breakeven,
    /// Pessimistic bound (all inputs at `hi`): highest η* required.
    pub hi: Breakeven,
    /// Data-only classes (#142's form), optimistic bound (`lo`).
    pub data_only_lo: Breakeven,
    /// Data-only classes (#142's form), pessimistic bound (`hi`).
    pub data_only_hi: Breakeven,
}

impl EtaBreakeven {
    /// Format the all-classes `[lo, hi]` breakeven band for tables.
    pub fn range_text(self) -> String {
        if self.lo == self.hi {
            self.lo.to_string()
        } else {
            format!("{}..{}", self.lo, self.hi)
        }
    }

    /// Format the data-only `[lo, hi]` breakeven band for tables.
    pub fn data_only_text(self) -> String {
        if self.data_only_lo == self.data_only_hi {
            self.data_only_lo.to_string()
        } else {
            format!("{}..{}", self.data_only_lo, self.data_only_hi)
        }
    }
}

/// Closed-form breakeven η* for `fixed_ratio + (1 − η) · dynamic_ratio == 1`,
/// where both ratios are finite and non-negative.
pub fn eta_breakeven_point(fixed_ratio: f64, dynamic_ratio: f64) -> Breakeven {
    if fixed_ratio + dynamic_ratio <= 1.0 {
        Breakeven::Always
    } else if fixed_ratio > 1.0 {
        Breakeven::Never
    } else {
        let eta = 1.0 - (1.0 - fixed_ratio) / dynamic_ratio;
        Breakeven::At(eta.clamp(0.0, 1.0))
    }
}

/// Closed-form breakeven η* over `p`'s low–high parameter bounds for
/// `counts`, using the same class validation and `N_CMOS` rules as
/// [`crate::estimate`].
pub fn eta_breakeven(
    p: &Params,
    counts: &[(&str, u64)],
    forward: &str,
    given: Option<(u64, Reference)>,
) -> Result<EtaBreakeven, String> {
    let priced_counts = priced_pairs(p, counts)?;
    let n_cmos = match given {
        Some((n, _)) => n,
        None => counts
            .iter()
            .find(|(n, _)| *n == forward)
            .map_or(0, |(_, n)| *n),
    };
    if n_cmos == 0 {
        return Err("N_CMOS is 0: no forward operation and no reference count".into());
    }
    Ok(solve_priced(p, priced_counts.as_slice(), n_cmos))
}

/// Closed-form breakeven η* for an existing [`Estimate`] under `p`.
pub fn eta_breakeven_of(p: &Params, e: &Estimate) -> Result<EtaBreakeven, String> {
    let priced_counts = priced_pairs(p, &e.counts)?;
    if e.n_cmos == 0 {
        return Err("N_CMOS is 0: no forward operation and no reference count".into());
    }
    Ok(solve_priced(p, priced_counts.as_slice(), e.n_cmos))
}

fn solve_priced(p: &Params, priced_counts: &[(&Cost, u64)], n_cmos: u64) -> EtaBreakeven {
    let (mut f_lo, mut d_lo) = (0.0, 0.0);
    let (mut f_hi, mut d_hi) = (0.0, 0.0);
    let (mut df_lo, mut dd_lo) = (0.0, 0.0);
    let (mut df_hi, mut dd_hi) = (0.0, 0.0);
    for &(c, n) in priced_counts {
        let nf = n as f64;
        let w_lo = nf * c.k.lo;
        let w_hi = nf * c.k.hi;
        match c.base {
            Base::Rev => {
                let fl = w_lo * p.e_cell.lo;
                let dl = w_lo * p.d.lo;
                let fh = w_hi * p.e_cell.hi;
                let dh = w_hi * p.d.hi;
                f_lo += fl;
                d_lo += dl;
                f_hi += fh;
                d_hi += dh;
                if c.data {
                    df_lo += fl;
                    dd_lo += dl;
                    df_hi += fh;
                    dd_hi += dh;
                }
            }
            Base::Cmos => {
                f_lo += w_lo;
                f_hi += w_hi;
                if c.data {
                    df_lo += w_lo;
                    df_hi += w_hi;
                }
            }
        }
    }
    let denom = n_cmos as f64;
    EtaBreakeven {
        lo: eta_breakeven_point(f_lo / denom, d_lo / denom),
        hi: eta_breakeven_point(f_hi / denom, d_hi / denom),
        data_only_lo: eta_breakeven_point(df_lo / denom, dd_lo / denom),
        data_only_hi: eta_breakeven_point(df_hi / denom, dd_hi / denom),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Calibration, Tag, Value, priced};

    fn synthetic_params(n: usize) -> Params {
        let v = Value {
            lo: 0.1,
            hi: 0.2,
            tag: Tag::I,
            source: "test".to_string(),
        };
        let costs = (0..n)
            .map(|i| Cost {
                class: format!("c{i}"),
                data: i == 0,
                base: if i == 0 { Base::Rev } else { Base::Cmos },
                k: Value {
                    lo: 0.01,
                    hi: 0.02,
                    tag: Tag::I,
                    source: "test".to_string(),
                },
            })
            .collect();
        Params {
            calibration: Calibration {
                calibrated: false,
                name: "syn".to_string(),
                gate_closed: false,
                source: "test".to_string(),
            },
            assumptions: Vec::new(),
            omitted: None,
            e_cell: v.clone(),
            d: v.clone(),
            eta: (vec![0.9], v),
            costs,
        }
    }

    #[test]
    fn priced_and_breakeven_cover_large_class_tables_and_error_order() {
        let given = Some((100, Reference::Given));
        for n in [18, 70] {
            let p = synthetic_params(n);
            let names: Vec<String> = (0..n).map(|i| format!("c{i}")).collect();
            let refs: Vec<&str> = names.iter().map(String::as_str).collect();
            let counts: Vec<(&str, u64)> = refs.iter().map(|&s| (s, 1)).collect();
            assert_eq!(priced(&p, &refs).expect("priced").len(), n);
            let b = eta_breakeven(&p, &counts, "c0", given).expect("be");
            assert_eq!(b.lo, Breakeven::Always);
            let mut bad = refs[..n - 1].to_vec();
            bad.push("extra");
            let err = priced(&p, &bad).unwrap_err();
            assert!(err.contains("priced but not counted"), "{err}");
            let mut extra = refs.clone();
            extra.push("extra");
            let err = priced(&p, &extra).unwrap_err();
            assert!(err.contains("has no cost"), "{err}");
        }
    }
}
