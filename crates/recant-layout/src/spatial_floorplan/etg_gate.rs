#![doc = "Static ETG/ATG routing-bound gate composition for Edition 2028 spatial floorplans."]

use crate::etg_floorplan::{
    EtgError, StaticEtgAtgResult, analyze_placement, from_spatial_floorplan_spec,
};

use super::{
    FloorplanError, FloorplanSolution, FloorplanSpec, Placement, Result, optimize_floorplan,
    verify_legal,
};

#[doc = "Edition 2028 spatial floorplan solution paired with static ETG/ATG routing-bound analysis."]
#[derive(Clone, Debug, PartialEq)]
pub struct VerifiedFloorplanSolution {
    #[doc = "Native Edition 2028 legal solution with wirelength, congestion, thermal, and delay scores."]
    pub solution: FloorplanSolution,
    #[doc = "Static ETG/ATG analysis of the baseline placement."]
    pub baseline_etg: StaticEtgAtgResult,
    #[doc = "Static ETG/ATG analysis of the optimized placement."]
    pub optimized_etg: StaticEtgAtgResult,
}

impl VerifiedFloorplanSolution {
    #[doc = "True iff every hyperedge in the optimized placement passes the fail-closed ATG routing bound."]
    pub const fn atg_passed(&self) -> bool {
        self.optimized_etg.atg_summary.all_pass
    }
}

fn map_etg_err(err: EtgError) -> FloorplanError {
    match err {
        EtgError::Overlap => FloorplanError::Overlap,
        EtgError::TierConflict | EtgError::FabricConflict(_) => FloorplanError::TierConflict,
        EtgError::NoPacking => FloorplanError::NoPacking,
        EtgError::NonFinite => FloorplanError::NonFinite,
        EtgError::InvalidPlacement => FloorplanError::InvalidPlacement,
        EtgError::Limit(k) => FloorplanError::Limit(k),
        EtgError::Invalid(k) => FloorplanError::Invalid(k),
        EtgError::NonCoprimeModuli => FloorplanError::Invalid("non_coprime_moduli"),
    }
}

#[doc = "Validate a `spatial_floorplan` placement with native checks and return its full static ETG/ATG analysis (including `atg_summary.all_pass`)."]
pub fn analyze_with_etg_gate(
    name: &str,
    spec: &FloorplanSpec,
    placement: &Placement,
) -> std::result::Result<StaticEtgAtgResult, EtgError> {
    verify_legal(spec, placement).map_err(|err| match err {
        FloorplanError::Overlap => EtgError::Overlap,
        FloorplanError::TierConflict => EtgError::TierConflict,
        FloorplanError::NoPacking => EtgError::NoPacking,
        FloorplanError::NonFinite => EtgError::NonFinite,
        FloorplanError::InvalidPlacement => EtgError::InvalidPlacement,
        FloorplanError::Limit(k) => EtgError::Limit(k),
        FloorplanError::Invalid(k) => EtgError::Invalid(k),
        FloorplanError::Inconsistent => EtgError::Invalid("inconsistent"),
    })?;
    let lifted = from_spatial_floorplan_spec(name, spec);
    analyze_placement(&lifted, &placement.origins)
}

#[doc = "Validate a `spatial_floorplan` placement with native checks AND fail closed if the static ATG routing bound fails."]
pub fn verify_with_etg_gate(
    name: &str,
    spec: &FloorplanSpec,
    placement: &Placement,
) -> std::result::Result<StaticEtgAtgResult, EtgError> {
    let res = analyze_with_etg_gate(name, spec, placement)?;
    if !res.atg_summary.all_pass {
        return if res.atg_summary.info_collapses > 0 {
            Err(EtgError::Invalid("atg_information_collapse"))
        } else {
            Err(EtgError::Limit("atg_wire_bound"))
        };
    }
    Ok(res)
}

#[doc = "Optimize an Edition 2028 floorplan and attach static ETG/ATG analysis without failing on under-provisioned ATG diagnostics."]
pub fn optimize_floorplan_analyzed(
    name: &str,
    spec: &FloorplanSpec,
) -> Result<VerifiedFloorplanSolution> {
    let solution = optimize_floorplan(spec)?;
    let baseline_etg =
        analyze_with_etg_gate(name, spec, &solution.baseline).map_err(map_etg_err)?;
    let optimized_etg =
        analyze_with_etg_gate(name, spec, &solution.optimized).map_err(map_etg_err)?;
    Ok(VerifiedFloorplanSolution {
        solution,
        baseline_etg,
        optimized_etg,
    })
}

#[doc = "Optimize an Edition 2028 floorplan, verify both placements via static ETG/ATG, and fail closed if the optimized placement fails the ATG gate."]
pub fn optimize_floorplan_verified(
    name: &str,
    spec: &FloorplanSpec,
) -> Result<VerifiedFloorplanSolution> {
    let out = optimize_floorplan_analyzed(name, spec)?;
    if !out.atg_passed() {
        return Err(FloorplanError::Limit("atg_gate_failed"));
    }
    Ok(out)
}
