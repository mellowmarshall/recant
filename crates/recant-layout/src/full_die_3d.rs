#![doc = "Two-tier resonant clock and Edition 2028 interconnect signoff. All models are [I] UNCALIBRATED."]

pub mod benchmarks;
pub mod drc;
mod report;
pub mod spice;
mod svg;

pub use crate::full_die::Schedule;
use crate::full_die::{FullDie, FullDieSpec, assemble_plane};
pub use crate::spatial_links::PROVENANCE;
use crate::spatial_links::{
    IslandRegion, KeepoutBox, LinkOverride, SpatialDieSpec, SpatialLinkAssembly, SpatialLinkError,
    SpatialLinkRules, SpatialLinkSpec, SpatialLinkType, TierCoord, route_for_drc,
};
use SpatialLinkError::Invalid;
pub use drc::check_co_drc;
pub use spice::validate_spice_deck;
pub use svg::render_floorplans;

/// Interconnect landing relative to the southwest corner of a placed core.
/// Offsets include the guard ring and the clearance to the channel.
#[derive(Clone, Debug)]
pub struct Landing {
    /// Bottom (0) or top (1).
    pub tier: u8,
    /// Local island name.
    pub island: String,
    /// Horizontal displacement in µm.
    pub dx_um: f64,
    /// Vertical displacement in µm.
    pub dy_um: f64,
}

impl Landing {
    fn resolve(&self, tiers: &[FullDie; 2]) -> Result<TierCoord, SpatialLinkError> {
        let site = tiers
            .get(usize::from(self.tier))
            .and_then(|d| {
                d.floorplan()
                    .islands
                    .iter()
                    .find(|s| s.spec.name == self.island)
            })
            .ok_or_else(|| Invalid(format!("unknown landing T{}.{}", self.tier, self.island)))?;
        Ok(TierCoord::new(
            self.tier,
            site.core.x0 as f64 + self.dx_um,
            site.core.y0 as f64 + self.dy_um,
        ))
    }
}

/// Directed spatial channel between two placed islands.
#[derive(Clone, Debug)]
pub struct Channel {
    /// Stack-wide identifier.
    pub name: String,
    /// Physical fabric.
    pub kind: SpatialLinkType,
    /// Driver landing.
    pub src: Landing,
    /// Receiver landing.
    pub dst: Landing,
    /// Parallel lanes or bumps.
    pub lanes: usize,
    /// Bits transferred per logical word.
    pub word_bits: usize,
    /// Per-channel routing parameters.
    pub overrides: LinkOverride,
}

/// Shared die outline, local clock plans and inter-island connectivity.
/// Supply all WDM traffic in `links`, leaving the local link lists empty.
#[derive(Clone, Debug)]
pub struct FullDie3dSpec {
    /// Design identifier.
    pub name: String,
    /// T0 and T1 in stacking order.
    pub tiers: [FullDieSpec; 2],
    /// Spatial routing and extraction parameters.
    pub rules: SpatialLinkRules,
    /// Channels in physical routing order.
    pub links: Vec<Channel>,
}

/// Checked geometry shared by the two tap assignments.
#[derive(Clone, Debug, PartialEq)]
pub struct FullDie3d {
    tiers: [FullDie; 2],
    spatial: SpatialLinkAssembly,
    endpoints: Vec<(String, String)>,
}

impl FullDie3d {
    /// Design identifier.
    pub fn name(&self) -> &str {
        self.spatial.name()
    }

    /// Placed planes with both extractions in each clock domain.
    pub fn tiers(&self) -> &[FullDie; 2] {
        &self.tiers
    }

    /// All four interconnect classes in global die coordinates.
    pub fn spatial(&self) -> &SpatialLinkAssembly {
        &self.spatial
    }

    /// Maximum within-island skew. Separate domains have independent phase origins.
    pub fn worst_skew_ps(&self, schedule: Schedule) -> f64 {
        self.tiers
            .iter()
            .flat_map(FullDie::clocks)
            .map(|c| c.extraction(schedule).skew_ps)
            .fold(0.0, f64::max)
    }
}

fn tier_name(tier: u8, name: &str) -> String {
    format!("T{tier}.{name}")
}

/// Place both planes before resolving the interconnect landings. Only publish
/// an assembly after both schedule checks and all spatial rules pass.
pub fn assemble_full_die_3d(spec: &FullDie3dSpec) -> Result<FullDie3d, SpatialLinkError> {
    if spec.rules.tier_count != 2 || spec.tiers.iter().any(|p| !p.design.links.is_empty()) {
        return Err(Invalid(
            "expected two planes with all channels in the spatial fabric".into(),
        ));
    }
    let build =
        |t: usize| assemble_plane(&spec.tiers[t]).map_err(|e| Invalid(format!("T{t}: {e}")));
    let tiers = [build(0)?, build(1)?];
    drc::check_bounds(&tiers, &spec.rules)?;
    let mut layout = SpatialDieSpec {
        name: spec.name.clone(),
        rules: SpatialLinkRules {
            wdm_mrr_keepout_um: spec.rules.wdm_mrr_keepout_um.max(15.),
            ..spec.rules
        },
        islands: Vec::new(),
        links: Vec::new(),
    };
    for (tier, plane) in tiers.iter().enumerate() {
        let tier = tier as u8;
        for kind in SpatialLinkType::ALL {
            if !spec
                .links
                .iter()
                .any(|l| l.kind == kind && (l.src.tier == tier || l.dst.tier == tier))
            {
                return Err(Invalid(format!("missing {kind:?} on T{tier}")));
            }
        }
        for site in &plane.floorplan().islands {
            let k = site.keepout();
            layout.islands.push(IslandRegion {
                name: tier_name(tier, &site.spec.name),
                bounds: KeepoutBox::new(tier, k.x0 as f64, k.y0 as f64, k.x1 as f64, k.y1 as f64),
            });
        }
    }
    let mut endpoints = Vec::new();
    for link in &spec.links {
        let src = link.src.resolve(&tiers)?;
        let dst = link.dst.resolve(&tiers)?;
        endpoints.push((
            tier_name(src.tier, &link.src.island),
            tier_name(dst.tier, &link.dst.island),
        ));
        layout.links.push(SpatialLinkSpec {
            name: link.name.clone(),
            kind: link.kind,
            src,
            dst,
            lanes: link.lanes,
            word_bits: link.word_bits,
            overrides: link.overrides,
        });
    }
    let die = FullDie3d {
        tiers,
        spatial: route_for_drc(&layout)?,
        endpoints,
    };
    check_co_drc(&die)?;
    Ok(die)
}
