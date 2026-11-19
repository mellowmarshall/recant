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

use crate::{Base, Cost, Estimate, Params, Reference, Value, priced};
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
    let names: Vec<&str> = counts.iter().map(|(n, _)| *n).collect();
    let costs = priced(p, &names)?;
    let priced_counts: Vec<(&Cost, u64)> = costs
        .into_iter()
        .zip(counts.iter().map(|(_, n)| *n))
        .collect();
    let fwd = counts.iter().find(|(n, _)| *n == forward).map(|(_, n)| *n);
    let n_cmos = match given {
        Some((n, _)) => n,
        None => fwd.unwrap_or(0),
    };
    if n_cmos == 0 {
        return Err("N_CMOS is 0: no forward operation and no reference count".into());
    }
    Ok(solve_priced(p, &priced_counts, n_cmos))
}

/// Closed-form breakeven η* for an existing [`Estimate`] under `p`.
pub fn eta_breakeven_of(p: &Params, e: &Estimate) -> Result<EtaBreakeven, String> {
    let counts: Vec<(&str, u64)> = e.counts.iter().map(|(n, c)| (n.as_str(), *c)).collect();
    eta_breakeven(p, &counts, "forward", Some((e.n_cmos, e.reference)))
}

fn solve_priced(p: &Params, priced_counts: &[(&Cost, u64)], n_cmos: u64) -> EtaBreakeven {
    let solve = |hi: bool, data_only: bool| -> Breakeven {
        let at = |v: &Value| if hi { v.hi } else { v.lo };
        let e_cell = at(&p.e_cell);
        let d = at(&p.d);
        let mut fixed = 0.0;
        let mut dyn_part = 0.0;
        for &(c, n) in priced_counts {
            if data_only && !c.data {
                continue;
            }
            let w = n as f64 * at(&c.k);
            match c.base {
                Base::Rev => {
                    fixed += w * e_cell;
                    dyn_part += w * d;
                }
                Base::Cmos => {
                    fixed += w;
                }
            }
        }
        let denom = n_cmos as f64;
        eta_breakeven_point(fixed / denom, dyn_part / denom)
    };
    EtaBreakeven {
        lo: solve(false, false),
        hi: solve(true, false),
        data_only_lo: solve(false, true),
        data_only_hi: solve(true, true),
    }
}
