use super::{
    BTreeSet, GalsExecutor, IslandSpec, LinkProfile, Plan, Port, RegionImage, SpatialChannel,
    SpatialFabricError,
};
use crate::gals_island::Island;
use crate::op::Op;
use crate::spatial_fabric::channel::{build_profile, build_region_profile};

pub(super) enum Programs {
    Arrays(Vec<Plan>),
    Regions(RegionImage),
}

pub(super) fn check_ports(
    plans: &[(IslandSpec, Plan)],
    channels: &[SpatialChannel],
) -> Result<(), SpatialFabricError> {
    let mut required = BTreeSet::<(Port, bool)>::new();
    for ch in channels {
        if ch.from.0 == ch.to.0 {
            return Err(SpatialFabricError::SelfLoop { island: ch.from.0 });
        }
        required.insert((ch.from, true));
        required.insert((ch.to, false));
    }
    let mut missing = required.clone();
    for (id, (_, plan)) in plans.iter().enumerate() {
        let config = &plan.config;
        for slot in config.segments.iter().flat_map(|s| &s.slots) {
            for (pe, &op) in slot.iter().enumerate() {
                let Some(port) = op.dir().and_then(|d| config.topo.port(pe, d)) else {
                    continue;
                };
                let side = (
                    (id, port),
                    matches!(op, Op::Send { .. } | Op::Unsend { .. }),
                );
                if matches!(op, Op::Unsend { .. } | Op::Unrecv { .. }) && required.contains(&side) {
                    return Err(SpatialFabricError::Invalid("inverse move on channel"));
                }
                if matches!(op, Op::Unsend { .. }) {
                    return Err(SpatialFabricError::Invalid("unsend on external output"));
                }
                missing.remove(&side);
            }
        }
    }
    if !missing.is_empty() {
        return Err(SpatialFabricError::Invalid(
            "missing or misdirected channel port",
        ));
    }
    Ok(())
}

pub(super) fn build_gals(
    islands: &[IslandSpec],
    programs: &Programs,
    channels: &[SpatialChannel],
) -> Result<(GalsExecutor, Vec<LinkProfile>), SpatialFabricError> {
    let mut profiles = Vec::with_capacity(channels.len());
    let mut prebuilt = Vec::with_capacity(channels.len());
    for (i, ch) in channels.iter().enumerate() {
        if ch.from.0 == ch.to.0 {
            return Err(SpatialFabricError::SelfLoop { island: ch.from.0 });
        }
        if ch.from.0 >= islands.len() || ch.to.0 >= islands.len() {
            return Err(SpatialFabricError::Invalid("channel island index"));
        }
        let from = &islands[ch.from.0];
        let to = &islands[ch.to.0];
        let (channel, profile) = match programs {
            Programs::Arrays(_) => build_profile(ch.spec, from, to)?,
            Programs::Regions(image) => {
                let (mut channel, profile) =
                    build_region_profile(ch.spec, from, to, image.widths[i])?;
                channel.seed(&image.resident[i]);
                (channel, profile)
            }
        };
        profiles.push(profile);
        prebuilt.push(channel);
    }
    let plans = match programs {
        Programs::Regions(image) => {
            let cores = islands
                .iter()
                .zip(&image.programs)
                .map(|(spec, plan)| Island::new(spec.clock, plan.instantiate()))
                .collect();
            return Ok((GalsExecutor::assemble(cores, prebuilt), profiles));
        }
        Programs::Arrays(plans) => plans,
    };
    let gals_plans = islands
        .iter()
        .zip(plans.iter().cloned())
        .map(|(spec, plan)| (spec.clock, plan))
        .collect();
    let routes = channels
        .iter()
        .zip(prebuilt)
        .map(|(ch, built)| (ch.from, ch.to, built));
    let machine = GalsExecutor::connect(gals_plans, routes, |built, _, _| Ok(built))?;
    Ok((machine, profiles))
}
