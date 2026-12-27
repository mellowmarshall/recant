#![doc = "4-link Edition 2028 spatial interconnect physical router, multi-domain Co-DRC, parasitic extraction, SPICE, SVG, and signoff reports."]

pub mod benchmarks;
pub mod drc;
mod drc_cross_domain;
mod drc_geometry;
mod drc_pairwise;
pub mod extract;
pub mod geometry;
mod report;
pub mod router;
pub mod rules;
pub mod spice;
pub(crate) mod svg;
pub mod types;

use std::collections::BTreeSet;

pub use drc::{CoDrcViolation, check_spatial_co_drc};
pub use extract::{LinkParasitics, LinkPiSegment};
pub use geometry::{
    DiffPairLane, HybridBondGeometry, OpticalWdmGeometry, RoutedGeometry, RoutedSpatialLink,
    SerDesGeometry, SyncWireGeometry, WireSegment,
};
pub use rules::SpatialLinkRules;
pub use spice::{ParsedSubckt, validate_spice_deck};
pub use types::{
    IslandRegion, KeepoutBox, LinkOverride, SpatialDieSpec, SpatialLinkError, SpatialLinkSpec,
    SpatialLinkType, TierCoord,
};

/// Calibration provenance badge for all analytical interconnect models.
pub const PROVENANCE: &str = "[I] UNCALIBRATED";

/// Canonical JSON schema version for spatial link signoff exports.
pub const SCHEMA_VERSION: &str = "recant.layout.spatial_links.v1";

/// Checked, immutable 4-link spatial routing and extraction assembly.
#[derive(Clone, Debug, PartialEq)]
pub struct SpatialLinkAssembly {
    pub(crate) name: String,
    pub(crate) rules: SpatialLinkRules,
    pub(crate) islands: Vec<IslandRegion>,
    pub(crate) links: Vec<RoutedSpatialLink>,
}

impl SpatialLinkAssembly {
    /// Design identifier.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Physical rules used for routing, extraction, and Co-DRC.
    pub const fn rules(&self) -> &SpatialLinkRules {
        &self.rules
    }

    /// Active transistor island keepouts in input order.
    pub fn islands(&self) -> &[IslandRegion] {
        &self.islands
    }

    /// Routed links with geometry and parasitics in input order.
    pub fn links(&self) -> &[RoutedSpatialLink] {
        &self.links
    }
}

fn validate_opt_positive(val: Option<f64>, label: &str) -> Result<(), SpatialLinkError> {
    if let Some(v) = val
        && (!v.is_finite() || v <= 0.0)
    {
        return Err(SpatialLinkError::Invalid(format!(
            "invalid non-positive or non-finite {label}"
        )));
    }
    Ok(())
}

pub(crate) fn validate_spec(spec: &SpatialDieSpec) -> Result<(), SpatialLinkError> {
    validate_inputs(&spec.name, &spec.rules, &spec.islands, spec.links.iter())
}

fn validate_inputs<'a>(
    name: &str,
    r: &SpatialLinkRules,
    islands: &[IslandRegion],
    links: impl ExactSizeIterator<Item = &'a SpatialLinkSpec>,
) -> Result<(), SpatialLinkError> {
    r.validate()?;
    if name.trim().is_empty() || links.len() == 0 {
        return Err(SpatialLinkError::Invalid(
            "expected a non-empty design name and at least one spatial link".into(),
        ));
    }
    let mut island_names = BTreeSet::new();
    for island in islands {
        if island.name.trim().is_empty()
            || !island_names.insert(&island.name)
            || !island
                .bounds
                .is_valid_in(r.die_width_um, r.die_height_um, r.tier_count)
        {
            return Err(SpatialLinkError::Invalid(format!(
                "invalid or duplicate island {}",
                island.name
            )));
        }
    }
    let mut link_names = BTreeSet::new();
    for link in links {
        if link.name.trim().is_empty()
            || !link_names.insert(&link.name)
            || link.lanes == 0
            || link.word_bits == 0
        {
            return Err(SpatialLinkError::Invalid(format!(
                "invalid, duplicate, or zero-lane link {}",
                link.name
            )));
        }
        if !link
            .src
            .is_valid_in(r.die_width_um, r.die_height_um, r.tier_count)
            || !link
                .dst
                .is_valid_in(r.die_width_um, r.die_height_um, r.tier_count)
        {
            return Err(SpatialLinkError::Invalid(format!(
                "endpoint out of die or tier bounds on {}",
                link.name
            )));
        }
        if link.kind.is_vertical_3d() {
            if link.src.tier == link.dst.tier {
                return Err(SpatialLinkError::Invalid(format!(
                    "3D HybridBond {} cannot connect endpoints on the same tier {}",
                    link.name, link.src.tier
                )));
            }
        } else {
            if link.src.tier != link.dst.tier {
                return Err(SpatialLinkError::Invalid(format!(
                    "planar {} link {} cannot span tiers {} and {}",
                    link.kind.label(),
                    link.name,
                    link.src.tier,
                    link.dst.tier
                )));
            }
            if link.src.manhattan_um(link.dst) <= 0.0 {
                return Err(SpatialLinkError::Invalid(format!(
                    "zero-length degenerate planar link {}",
                    link.name
                )));
            }
        }
        let ov = link.overrides;
        validate_opt_positive(ov.wire_width_um, "wire_width_um")?;
        validate_opt_positive(ov.bump_pitch_um, "bump_pitch_um")?;
        validate_opt_positive(ov.tsv_diameter_um, "tsv_diameter_um")?;
        if link.kind == SpatialLinkType::HybridBond
            && ov.tsv_diameter_um.unwrap_or(r.hybrid_tsv_diameter_um)
                >= ov.bump_pitch_um.unwrap_or(r.hybrid_min_pitch_um)
        {
            return Err(SpatialLinkError::Invalid(format!(
                "TSV diameter must be smaller than bump pitch on {}",
                link.name
            )));
        }
        validate_opt_positive(ov.koz_um, "koz_um")?;
        validate_opt_positive(ov.shield_spacing_um, "shield_spacing_um")?;
        validate_opt_positive(ov.bend_radius_um, "bend_radius_um")?;
        if let Some(s) = ov.pair_skew_offset_um
            && (!s.is_finite() || s < 0.0)
        {
            return Err(SpatialLinkError::Invalid(
                "invalid negative or non-finite pair_skew_offset_um".into(),
            ));
        }
        if let Some(y) = ov.detour_y_um
            && (!y.is_finite() || y < 0.0 || y > r.die_height_um)
        {
            return Err(SpatialLinkError::Invalid(
                "detour_y_um out of die bounds".into(),
            ));
        }
    }
    Ok(())
}

/// Route all 4 spatial interconnect classes, extract distributed parasitics,
/// and enforce independent multi-domain Co-DRC before returning the assembly.
pub fn route_spatial_links(spec: &SpatialDieSpec) -> Result<SpatialLinkAssembly, SpatialLinkError> {
    let assembly = route_for_drc(spec)?;
    check_spatial_co_drc(&assembly)?;
    Ok(assembly)
}

/// Let the stack verifier collect spatial and clock witnesses together.
pub(crate) fn route_for_drc(
    spec: &SpatialDieSpec,
) -> Result<SpatialLinkAssembly, SpatialLinkError> {
    validate_spec(spec)?;
    let links = router::route_all(spec)?;
    Ok(SpatialLinkAssembly {
        name: spec.name.clone(),
        rules: spec.rules,
        islands: spec.islands.clone(),
        links,
    })
}

#[cfg(test)]
mod drc_tests;
#[cfg(test)]
mod report_tests;
#[cfg(test)]
mod spice_tests;
#[cfg(test)]
mod tests;
