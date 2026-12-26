//! Comparison predicate helpers for [`crate::local_bounds`].

use crate::local_bounds_eval::{
    is_nonneg, max_of, parse_signed_const, sign_bit, tighten, var_name,
};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pred {
    Eq,
    Ne,
    Ult,
    Ule,
    Ugt,
    Uge,
    Slt,
    Sle,
    Sgt,
    Sge,
}

impl Pred {
    pub(crate) fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "eq" => Self::Eq,
            "ne" => Self::Ne,
            "ult" => Self::Ult,
            "ule" => Self::Ule,
            "ugt" => Self::Ugt,
            "uge" => Self::Uge,
            "slt" => Self::Slt,
            "sle" => Self::Sle,
            "sgt" => Self::Sgt,
            "sge" => Self::Sge,
            _ => return None,
        })
    }

    pub(crate) fn invert(self) -> Self {
        match self {
            Self::Eq => Self::Ne,
            Self::Ne => Self::Eq,
            Self::Ult => Self::Uge,
            Self::Ule => Self::Ugt,
            Self::Ugt => Self::Ule,
            Self::Uge => Self::Ult,
            Self::Slt => Self::Sge,
            Self::Sle => Self::Sgt,
            Self::Sgt => Self::Sle,
            Self::Sge => Self::Slt,
        }
    }

    pub(crate) fn swap(self) -> Self {
        match self {
            Self::Eq | Self::Ne => self,
            Self::Ult => Self::Ugt,
            Self::Ule => Self::Uge,
            Self::Ugt => Self::Ult,
            Self::Uge => Self::Ule,
            Self::Slt => Self::Sgt,
            Self::Sle => Self::Sge,
            Self::Sgt => Self::Slt,
            Self::Sge => Self::Sle,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct IcmpInfo {
    pub(crate) pred: Pred,
    pub(crate) bits: u32,
    pub(crate) lhs: String,
    pub(crate) rhs: String,
}

/// Apply one dominating branch comparison fact to per-block bound maps.
pub(crate) fn apply_cmp_fact(
    pred: Pred,
    bits: u32,
    lhs: &str,
    rhs: &str,
    bmax: &mut HashMap<String, u32>,
    bnn: &mut HashSet<String>,
    bnz: &mut HashSet<String>,
) {
    let Some(x) = var_name(lhs) else { return };
    if let Some(ks) = parse_signed_const(rhs, bits) {
        match pred {
            Pred::Sge if ks >= 0 => {
                bnn.insert(x.to_string());
                if ks >= 1 {
                    bnz.insert(x.to_string());
                }
            }
            Pred::Sgt if ks >= -1 => {
                bnn.insert(x.to_string());
                if ks >= 0 {
                    bnz.insert(x.to_string());
                }
            }
            Pred::Ne if ks == 0 => {
                bnz.insert(x.to_string());
            }
            Pred::Ugt if ks >= 0 => {
                bnz.insert(x.to_string());
            }
            _ => {}
        }
    }
    let Some(ru) = max_of(rhs, bits, bmax) else {
        return;
    };
    let x_nn = is_nonneg(lhs, bits, bmax, bnn);
    let r_nn = is_nonneg(rhs, bits, bmax, bnn);
    let bound = match pred {
        Pred::Ult if ru >= 1 => Some(ru - 1),
        Pred::Ule | Pred::Eq => Some(ru),
        Pred::Slt if x_nn && r_nn && ru >= 1 => Some(ru - 1),
        Pred::Sle if x_nn && r_nn => Some(ru),
        _ => None,
    };
    if let Some(m) = bound {
        tighten(bmax, x, m);
        if u64::from(m) < sign_bit(bits) {
            bnn.insert(x.to_string());
        }
    }
}
