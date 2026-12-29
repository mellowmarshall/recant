#![doc = "Arithmetic Tensor Geometry (ATG) alpha + beta < 1 fail-closed wire-capacity design gate."]

use std::collections::BTreeMap;

use super::{EtgError, Result};

fn gcd(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        let r = a % b;
        a = b;
        b = r;
    }
    a
}

#[doc = "Euclidean quantization error specification yielding exponent alpha in [0, 1]."]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct QuantizationSpec {
    #[doc = "Full logical word width log2(d) in bits."]
    pub total_bits: u16,
    #[doc = "Dropped least-significant bits via Euclidean quantization."]
    pub dropped_lsb_bits: f64,
}

impl QuantizationSpec {
    #[doc = "Compute normalized Euclidean quantization error exponent alpha = dropped / total."]
    pub fn alpha(&self) -> Result<f64> {
        if self.total_bits == 0
            || !self.dropped_lsb_bits.is_finite()
            || self.dropped_lsb_bits < 0.0
            || self.dropped_lsb_bits > f64::from(self.total_bits)
        {
            return Err(EtgError::Invalid("quantization_spec"));
        }
        Ok(self.dropped_lsb_bits / f64::from(self.total_bits))
    }
}

#[doc = "Residue Number System (RNS) modular truncation specification yielding p-adic error beta."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RnsModuli {
    #[doc = "Full pairwise-coprime RNS modulus base."]
    pub full_moduli: Vec<u64>,
    #[doc = "Sub-base of moduli retained after modular truncation."]
    pub retained_moduli: Vec<u64>,
}

impl RnsModuli {
    #[doc = "Verify pairwise coprimality and subset validity, then compute beta = 1 - log2(M_kept)/log2(M_full)."]
    pub fn beta(&self) -> Result<f64> {
        if self.full_moduli.is_empty() || self.full_moduli.iter().any(|&m| m < 2) {
            return Err(EtgError::Invalid("rns_full_moduli"));
        }
        for i in 0..self.full_moduli.len() {
            for j in (i + 1)..self.full_moduli.len() {
                if gcd(self.full_moduli[i], self.full_moduli[j]) != 1 {
                    return Err(EtgError::NonCoprimeModuli);
                }
            }
        }
        let mut counts: BTreeMap<u64, usize> = BTreeMap::new();
        for &m in &self.full_moduli {
            *counts.entry(m).or_insert(0) += 1;
        }
        for &m in &self.retained_moduli {
            let Some(slot) = counts.get_mut(&m) else {
                return Err(EtgError::Invalid("rns_retained_not_subset"));
            };
            if *slot == 0 {
                return Err(EtgError::Invalid("rns_retained_not_subset"));
            }
            *slot -= 1;
        }
        let log_full: f64 = self.full_moduli.iter().map(|&m| (m as f64).log2()).sum();
        let log_kept: f64 = self
            .retained_moduli
            .iter()
            .map(|&m| (m as f64).log2())
            .sum();
        if !log_full.is_finite() || log_full <= 0.0 || !log_kept.is_finite() {
            return Err(EtgError::NonFinite);
        }
        Ok((1.0 - log_kept / log_full).clamp(0.0, 1.0))
    }
}

#[doc = "Input parameters for one hyperedge audited by the ATG design gate."]
#[derive(Clone, Debug, PartialEq)]
pub struct AtgGateInput {
    #[doc = "Hyperedge or bus identifier."]
    pub net_id: String,
    #[doc = "Number of connected sites k."]
    pub terminal_count: usize,
    #[doc = "Effective ETG perimeter in micrometres (2D convex-hull perimeter plus 2 * vertical 3D span)."]
    pub hull_perimeter_um: f64,
    #[doc = "Full logical bit width log2(d)."]
    pub bit_width: u16,
    #[doc = "Euclidean quantization error exponent alpha in [0, 1]."]
    pub alpha: f64,
    #[doc = "Modular/RNS p-adic truncation error exponent beta in [0, 1]."]
    pub beta: f64,
    #[doc = "Wire capacity independently provisioned by physical routing channels in bit-um."]
    pub provisioned_capacity_bit_um: f64,
}

#[doc = "Fail-closed verdict of the Arithmetic Tensor Geometry gate."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AtgVerdict {
    #[doc = "alpha + beta < 1 and provisioned wire capacity satisfies the ATG lower bound."]
    Pass,
    #[doc = "alpha + beta < 1 yet provisioned capacity falls strictly below (1 - alpha - beta) * ETG bound."]
    WireBoundViolation,
    #[doc = "alpha + beta >= 1: combined Euclidean and p-adic truncation collapses distinguishing information."]
    InformationCollapse,
}

impl AtgVerdict {
    #[doc = "Canonical lowercase verdict token."]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pass => "pass",
            Self::WireBoundViolation => "wire_bound_violation",
            Self::InformationCollapse => "information_collapse",
        }
    }

    #[doc = "True only when the design passes both information preservation and wire-capacity bounds."]
    pub const fn is_pass(self) -> bool {
        matches!(self, Self::Pass)
    }
}

#[doc = "Detailed per-net ATG gate audit record."]
#[derive(Clone, Debug, PartialEq)]
pub struct AtgGateReport {
    #[doc = "Hyperedge identifier."]
    pub net_id: String,
    #[doc = "Euclidean quantization error exponent alpha."]
    pub alpha: f64,
    #[doc = "Modular/RNS p-adic truncation error exponent beta."]
    pub beta: f64,
    #[doc = "Combined truncation sum alpha + beta."]
    pub alpha_plus_beta: f64,
    #[doc = "Remaining effective information fraction max(0, 1 - alpha - beta)."]
    pub remaining_info_fraction: f64,
    #[doc = "Uncompressed ETG wire-capacity lower bound 0.5 * Perim * bit_width in bit-um."]
    pub etg_lower_bound_bit_um: f64,
    #[doc = "ATG wire-capacity lower bound (1 - alpha - beta) * ETG in bit-um."]
    pub atg_lower_bound_bit_um: f64,
    #[doc = "Provisioned wire capacity in bit-um."]
    pub provisioned_capacity_bit_um: f64,
    #[doc = "Signed margin provisioned - atg_lower_bound in bit-um."]
    pub margin_bit_um: f64,
    #[doc = "Minimum extra bit-lanes required across the hull half-perimeter to close any deficit."]
    pub required_extra_bits: u32,
    #[doc = "Fail-closed ATG verdict."]
    pub verdict: AtgVerdict,
    #[doc = "Diagnostic explanation."]
    pub diagnostic: String,
}

#[doc = "Aggregate ATG gate verdict across an entire multi-net floorplan."]
#[derive(Clone, Debug, PartialEq)]
pub struct AtgDesignSummary {
    #[doc = "Euclidean quantization error exponent alpha used across the audited design."]
    pub alpha: f64,
    #[doc = "Modular/RNS p-adic error exponent beta used across the audited design."]
    pub beta: f64,
    #[doc = "All per-net audit reports in input order."]
    pub reports: Vec<AtgGateReport>,
    #[doc = "Count of passing nets."]
    pub passed: usize,
    #[doc = "Count of nets failing the ATG wire-capacity lower bound."]
    pub wire_violations: usize,
    #[doc = "Count of nets failing due to alpha + beta >= 1 information collapse."]
    pub info_collapses: usize,
    #[doc = "True iff every audited net passed."]
    pub all_pass: bool,
}

#[doc = "Audit a single hyperedge against the exact ATG alpha + beta < 1 wire-capacity lower bound."]
pub fn evaluate_atg_gate(input: &AtgGateInput) -> Result<AtgGateReport> {
    if input.net_id.trim().is_empty()
        || input.terminal_count < 2
        || input.bit_width == 0
        || !input.hull_perimeter_um.is_finite()
        || input.hull_perimeter_um < 0.0
        || !input.alpha.is_finite()
        || !(0.0..=1.0).contains(&input.alpha)
        || !input.beta.is_finite()
        || !(0.0..=1.0).contains(&input.beta)
        || !input.provisioned_capacity_bit_um.is_finite()
        || input.provisioned_capacity_bit_um < 0.0
    {
        return Err(EtgError::Invalid("atg_gate_input"));
    }
    let alpha_plus_beta = input.alpha + input.beta;
    let etg_lower = 0.5 * input.hull_perimeter_um * f64::from(input.bit_width);
    if !alpha_plus_beta.is_finite() || !etg_lower.is_finite() {
        return Err(EtgError::NonFinite);
    }
    if alpha_plus_beta >= 1.0 {
        return Ok(AtgGateReport {
            net_id: input.net_id.clone(),
            alpha: input.alpha,
            beta: input.beta,
            alpha_plus_beta,
            remaining_info_fraction: 0.0,
            etg_lower_bound_bit_um: etg_lower,
            atg_lower_bound_bit_um: 0.0,
            provisioned_capacity_bit_um: input.provisioned_capacity_bit_um,
            margin_bit_um: -etg_lower,
            required_extra_bits: u32::from(input.bit_width),
            verdict: AtgVerdict::InformationCollapse,
            diagnostic: format!(
                "FAIL-CLOSED: alpha+beta={alpha_plus_beta:.6} >= 1 collapses full dynamic range on {}",
                input.net_id
            ),
        });
    }
    let remaining = 1.0 - alpha_plus_beta;
    let atg_lower = remaining * etg_lower;
    if !atg_lower.is_finite() {
        return Err(EtgError::NonFinite);
    }
    let margin = input.provisioned_capacity_bit_um - atg_lower;
    let half_p = 0.5 * input.hull_perimeter_um;
    let (verdict, required_extra_bits, diagnostic) = if input.provisioned_capacity_bit_um
        < atg_lower
    {
        let deficit = atg_lower - input.provisioned_capacity_bit_um;
        let extra = if half_p > 0.0 {
            let raw = (deficit / half_p).ceil();
            if !raw.is_finite() || raw >= f64::from(u32::MAX) {
                u32::MAX
            } else {
                (raw as u32).max(1)
            }
        } else {
            1
        };
        (
            AtgVerdict::WireBoundViolation,
            extra,
            format!(
                "FAIL-CLOSED: {} provisions {:.3} bit-um < ATG bound {:.3} bit-um (alpha={:.3}, beta={:.3}, deficit={:.3}, need +{} bits)",
                input.net_id,
                input.provisioned_capacity_bit_um,
                atg_lower,
                input.alpha,
                input.beta,
                deficit,
                extra
            ),
        )
    } else {
        (
            AtgVerdict::Pass,
            0,
            format!(
                "PASS: {} provisions {:.3} bit-um >= ATG bound {:.3} bit-um (alpha+beta={:.3} < 1, margin={:.3})",
                input.net_id, input.provisioned_capacity_bit_um, atg_lower, alpha_plus_beta, margin
            ),
        )
    };
    Ok(AtgGateReport {
        net_id: input.net_id.clone(),
        alpha: input.alpha,
        beta: input.beta,
        alpha_plus_beta,
        remaining_info_fraction: remaining,
        etg_lower_bound_bit_um: etg_lower,
        atg_lower_bound_bit_um: atg_lower,
        provisioned_capacity_bit_um: input.provisioned_capacity_bit_um,
        margin_bit_um: margin,
        required_extra_bits,
        verdict,
        diagnostic,
    })
}

#[doc = "Audit a collection of hyperedges fail-closed under the ATG design gate."]
pub fn check_design_atg_gate(inputs: &[AtgGateInput]) -> Result<AtgDesignSummary> {
    if inputs.is_empty() {
        return Err(EtgError::Invalid("empty_atg_inputs"));
    }
    let mut reports = Vec::with_capacity(inputs.len());
    let mut passed = 0;
    let mut wire_violations = 0;
    let mut info_collapses = 0;
    for item in inputs {
        let rep = evaluate_atg_gate(item)?;
        match rep.verdict {
            AtgVerdict::Pass => passed += 1,
            AtgVerdict::WireBoundViolation => wire_violations += 1,
            AtgVerdict::InformationCollapse => info_collapses += 1,
        }
        reports.push(rep);
    }
    Ok(AtgDesignSummary {
        alpha: reports[0].alpha,
        beta: reports[0].beta,
        all_pass: wire_violations == 0 && info_collapses == 0,
        reports,
        passed,
        wire_violations,
        info_collapses,
    })
}
