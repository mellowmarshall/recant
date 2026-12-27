//! Directional link-profile construction and per-channel statistics for the
//! four swappable physical spatial channel descriptors.

use recant_energy::WORD_BITS;

use crate::gals_channel::{Channel, Transit};
use crate::gals_exec::Dir;
use crate::gals_wdm::LinkStats;
use crate::hetero_bridge::{IslandSpec, IslandTech, Transceiver};

use super::horizon::SpatialLinkStats;
use super::{SpatialChannel, SpatialFabricError, SpatialLinkSpec, clocks_harmonic_aligned};

#[derive(Clone, Copy)]
pub(crate) struct LinkProfile {
    pub(crate) synchronizer_active: bool,
    pub(crate) fwd_flight_ps: u64,
    pub(crate) bwd_flight_ps: u64,
    pub(crate) fwd_eo_per_word: u64,
    pub(crate) fwd_oe_per_word: u64,
    pub(crate) bwd_eo_per_word: u64,
    pub(crate) bwd_oe_per_word: u64,
    pub(crate) transport_pj_per_word: f64,
    pub(crate) fwd_conv_pj_per_word: f64,
    pub(crate) bwd_conv_pj_per_word: f64,
}

fn optical_boundary(from: IslandTech, to: IslandTech, tx: Transceiver) -> (u64, u64, u64, f64) {
    let from_opt = from == IslandTech::PhotonicMzi;
    let to_opt = to == IslandTech::PhotonicMzi;
    match (from_opt, to_opt) {
        (true, true) => (0, 0, 0, 0.0),
        (false, true) => (1, 0, tx.eo.latency_ps, tx.eo.pj_per_word),
        (true, false) => (0, 1, tx.oe.latency_ps, tx.oe.pj_per_word),
        (false, false) => (
            1,
            1,
            tx.eo.latency_ps + tx.oe.latency_ps,
            tx.eo.pj_per_word + tx.oe.pj_per_word,
        ),
    }
}

pub(crate) fn build_profile(
    spec: SpatialLinkSpec,
    from: &IslandSpec,
    to: &IslandSpec,
) -> Result<(Channel, LinkProfile), SpatialFabricError> {
    spec.validate(from.tech, to.tech, from.clock, to.clock)?;
    let profile = base_profile(spec, from, to);
    Ok((profile.channel(spec), profile))
}

/// An electrical medium terminates at electrical pins. An optical core
/// therefore needs an O/E adapter to launch and an E/O adapter to receive.
/// Keep the fabric's fixed per-word converter costs and flight delays
/// (including the SerDes serializer), and price transport at payload width.
pub(crate) fn build_region_profile(
    spec: SpatialLinkSpec,
    from: &IslandSpec,
    to: &IslandSpec,
    bits: u16,
) -> Result<(Channel, LinkProfile), SpatialFabricError> {
    let optical = matches!(spec, SpatialLinkSpec::OpticalWdm { .. });
    let pin = |tech| {
        if !optical && tech == IslandTech::PhotonicMzi {
            IslandTech::Adiabatic2Lal
        } else {
            tech
        }
    };
    spec.validate(pin(from.tech), pin(to.tech), from.clock, to.clock)?;
    let mut p = base_profile(spec, from, to);
    p.transport_pj_per_word *= f64::from(bits) / WORD_BITS as f64;
    if !optical {
        let tx = Transceiver::default();
        let src = u64::from(from.tech == IslandTech::PhotonicMzi);
        let dst = u64::from(to.tech == IslandTech::PhotonicMzi);
        p.fwd_oe_per_word = src;
        p.fwd_eo_per_word = dst;
        p.bwd_oe_per_word = dst;
        p.bwd_eo_per_word = src;
        p.fwd_conv_pj_per_word = src as f64 * tx.oe.pj_per_word + dst as f64 * tx.eo.pj_per_word;
        p.bwd_conv_pj_per_word = dst as f64 * tx.oe.pj_per_word + src as f64 * tx.eo.pj_per_word;
        p.fwd_flight_ps = p
            .fwd_flight_ps
            .checked_add(src * tx.oe.latency_ps + dst * tx.eo.latency_ps)
            .ok_or(SpatialFabricError::Invalid("adapter delay overflow"))?;
        p.bwd_flight_ps = p
            .bwd_flight_ps
            .checked_add(dst * tx.oe.latency_ps + src * tx.eo.latency_ps)
            .ok_or(SpatialFabricError::Invalid("adapter delay overflow"))?;
    }
    Ok((p.channel(spec), p))
}

fn base_profile(spec: SpatialLinkSpec, from: &IslandSpec, to: &IslandSpec) -> LinkProfile {
    match spec {
        SpatialLinkSpec::SyncWire {
            flight_ps,
            wire_pj_per_word,
            synchronizer_penalty_ps,
            synchronizer_pj_per_word,
            ..
        } => {
            let aligned = clocks_harmonic_aligned(from.clock, to.clock);
            let delay = if aligned {
                flight_ps
            } else {
                flight_ps + synchronizer_penalty_ps
            };
            let pj = if aligned {
                wire_pj_per_word
            } else {
                wire_pj_per_word + synchronizer_pj_per_word
            };
            LinkProfile {
                synchronizer_active: !aligned,
                fwd_flight_ps: delay,
                bwd_flight_ps: delay,
                fwd_eo_per_word: 0,
                fwd_oe_per_word: 0,
                bwd_eo_per_word: 0,
                bwd_oe_per_word: 0,
                transport_pj_per_word: pj,
                fwd_conv_pj_per_word: 0.0,
                bwd_conv_pj_per_word: 0.0,
            }
        }
        SpatialLinkSpec::HybridBond {
            flight_ps,
            bond_pj_per_word,
            ..
        } => LinkProfile {
            synchronizer_active: false,
            fwd_flight_ps: flight_ps,
            bwd_flight_ps: flight_ps,
            fwd_eo_per_word: 0,
            fwd_oe_per_word: 0,
            bwd_eo_per_word: 0,
            bwd_oe_per_word: 0,
            transport_pj_per_word: bond_pj_per_word,
            fwd_conv_pj_per_word: 0.0,
            bwd_conv_pj_per_word: 0.0,
        },
        SpatialLinkSpec::SerDes {
            flight_ps,
            serdes_pj_per_bit,
            ..
        } => LinkProfile {
            synchronizer_active: false,
            fwd_flight_ps: flight_ps,
            bwd_flight_ps: flight_ps,
            fwd_eo_per_word: 0,
            fwd_oe_per_word: 0,
            bwd_eo_per_word: 0,
            bwd_oe_per_word: 0,
            transport_pj_per_word: WORD_BITS as f64 * serdes_pj_per_bit,
            fwd_conv_pj_per_word: 0.0,
            bwd_conv_pj_per_word: 0.0,
        },
        SpatialLinkSpec::OpticalWdm {
            flight_ps,
            laser_comb_pj_per_bit,
            transceiver,
            ..
        } => {
            let laser_pj = WORD_BITS as f64 * laser_comb_pj_per_bit;
            let (fwd_eo, fwd_oe, fwd_conv_ps, fwd_conv_pj) =
                optical_boundary(from.tech, to.tech, transceiver);
            let (bwd_eo, bwd_oe, bwd_conv_ps, bwd_conv_pj) =
                optical_boundary(to.tech, from.tech, transceiver);
            LinkProfile {
                synchronizer_active: false,
                fwd_flight_ps: flight_ps + fwd_conv_ps,
                bwd_flight_ps: flight_ps + bwd_conv_ps,
                fwd_eo_per_word: fwd_eo,
                fwd_oe_per_word: fwd_oe,
                bwd_eo_per_word: bwd_eo,
                bwd_oe_per_word: bwd_oe,
                transport_pj_per_word: laser_pj,
                fwd_conv_pj_per_word: fwd_conv_pj,
                bwd_conv_pj_per_word: bwd_conv_pj,
            }
        }
    }
}

impl LinkProfile {
    fn channel(self, spec: SpatialLinkSpec) -> Channel {
        let forward = Transit {
            flight_ps: self.fwd_flight_ps,
            word_pj: self.transport_pj_per_word + self.fwd_conv_pj_per_word,
        };
        let backward = Transit {
            flight_ps: self.bwd_flight_ps,
            word_pj: self.transport_pj_per_word + self.bwd_conv_pj_per_word,
        };
        Channel::new(spec.depth(), spec.lanes(), forward, backward)
    }
}

pub(crate) fn link_stats(
    mut channel: SpatialChannel,
    profile: LinkProfile,
    direction: Dir,
    traffic: LinkStats,
) -> SpatialLinkStats {
    if direction == Dir::Backward {
        std::mem::swap(&mut channel.from, &mut channel.to);
    }
    let words = traffic.words;
    let (effective_flight_ps, eo_per_word, oe_per_word, conv_pj_per_word) = match direction {
        Dir::Forward => (
            profile.fwd_flight_ps,
            profile.fwd_eo_per_word,
            profile.fwd_oe_per_word,
            profile.fwd_conv_pj_per_word,
        ),
        Dir::Backward => (
            profile.bwd_flight_ps,
            profile.bwd_eo_per_word,
            profile.bwd_oe_per_word,
            profile.bwd_conv_pj_per_word,
        ),
    };
    SpatialLinkStats {
        kind: channel.spec.kind(),
        channel,
        synchronizer_active: profile.synchronizer_active,
        effective_flight_ps,
        traffic,
        eo_events: words * eo_per_word,
        oe_events: words * oe_per_word,
        transport_pj: words as f64 * profile.transport_pj_per_word,
        conversion_pj: words as f64 * conv_pj_per_word,
    }
}
