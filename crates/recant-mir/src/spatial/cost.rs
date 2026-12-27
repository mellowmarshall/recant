#![doc = "Analytical interconnect costs of a checked finite traversal."]

use super::{ChannelId, LinkKind, SpatialError, SpatialProgram, wf};
use crate::target::TargetArch;
use std::collections::BTreeMap;

/// Disclosure attached to both report formats.
pub const PROVENANCE: &str = "[I] UNCALIBRATED analytical link estimates. Latency sums word flights and serialization without overlap. Bandwidth is a ceiling. No hardware measurements.";

/// Schema for a single traversal in channel ID order.
pub const SCHEMA: &str = "recant.mir.spatial_cost.v1";

/// One directed link, including unused links.
#[derive(Clone, Debug, PartialEq)]
pub struct LinkCost {
    /// Channel identity.
    pub id: ChannelId,
    /// Declared label.
    pub name: String,
    /// Physical profile.
    pub link: LinkKind,
    /// Physical bits per word.
    pub word_bits: u16,
    /// Counted once per launch.
    pub words: usize,
    /// Optical boundary conversions or electrical transceivers per word.
    pub conversions_per_word: u8,
    /// Transmission plus endpoint energy.
    pub pj_per_word: f64,
    /// Propagation time.
    pub flight_ps: u64,
    /// Time to issue the physical bits on all available lanes.
    pub serialization_ps: u64,
    /// Propagation plus serialization per word.
    pub latency_ps: u64,
    /// Peak payload Gbit/s limited by the link and both clocks.
    pub bandwidth_gbps: f64,
    /// Energy summed over launched words.
    pub total_pj: f64,
    /// Sum of per-word latencies.
    pub total_latency_ps: u128,
}

/// Static costs across all channels.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CostReport {
    /// One row per declared channel.
    pub links: Vec<LinkCost>,
    /// Total transmissions, including zero words.
    pub total_words: usize,
    /// Total endpoint conversion events.
    pub total_conversions: u128,
    /// Total interconnect energy.
    pub total_pj: f64,
    /// Cumulative latency across all words, independent of scheduling.
    pub total_latency_ps: u128,
}

/// [I] UNCALIBRATED fixed assumptions. Parallel links have no serializer.
/// Serial lanes issue one bit per 10 ps, with eight lanes on the optical bus.
/// Energy is accumulated in integer fJ before conversion to pJ.
struct Profile {
    flight_ps: u64,
    serialization_ps: u64,
    conversions: u8,
    fj_per_bit: u64,
}

impl LinkKind {
    fn profile(self, src: TargetArch, dst: TargetArch, bits: u64) -> Profile {
        match self {
            Self::SyncWire => Profile {
                flight_ps: 20,
                serialization_ps: 0,
                conversions: 0,
                fj_per_bit: 10,
            },
            Self::HybridBond => Profile {
                flight_ps: 10,
                serialization_ps: 0,
                conversions: 0,
                fj_per_bit: 5,
            },
            Self::SerDes => Profile {
                flight_ps: 200,
                serialization_ps: bits * 10,
                conversions: 2,
                fj_per_bit: 125 + 2 * 250,
            },
            Self::OpticalWdm => {
                let conversions = u8::from(src != TargetArch::OpticalMzi)
                    + u8::from(dst != TargetArch::OpticalMzi);
                Profile {
                    flight_ps: 100,
                    serialization_ps: bits.div_ceil(8) * 10,
                    conversions,
                    fj_per_bit: 25 + 100 * u64::from(conversions),
                }
            }
        }
    }
}

/// Price a complete traversal once per pushed word, including reverse traffic.
pub fn report(p: &SpatialProgram) -> Result<CostReport, SpatialError> {
    let index = wf::index(&p.topology)?;
    let mut launches = BTreeMap::<ChannelId, usize>::new();
    for (_, op) in wf::checked_order(p, &index)? {
        if op.pushes()
            && let Some(key) = op.channel()
        {
            *launches.entry(key).or_default() += 1;
        }
    }
    let mut report = CostReport::default();
    let mut total_fj = 0;
    for (&id, ch) in &index.channels {
        let src = index.regions[&ch.src];
        let dst = index.regions[&ch.dst];
        let words = launches.get(&id).copied().unwrap_or_default();
        let bits = u64::from(ch.word_bits);
        let profile = ch.link.profile(src.arch, dst.arch, bits);
        let interval = src
            .clock_period_ps
            .max(dst.clock_period_ps)
            .max(profile.serialization_ps);
        let word_fj = bits * profile.fj_per_bit;
        let link_fj = u128::from(word_fj) * words as u128;
        let latency_ps = profile.flight_ps + profile.serialization_ps;
        let total_latency_ps = u128::from(latency_ps) * words as u128;
        total_fj += link_fj;
        report.total_words += words;
        report.total_conversions += u128::from(profile.conversions) * words as u128;
        report.total_latency_ps += total_latency_ps;
        report.links.push(LinkCost {
            id,
            name: ch.name.clone(),
            link: ch.link,
            word_bits: ch.word_bits,
            words,
            conversions_per_word: profile.conversions,
            pj_per_word: word_fj as f64 / 1000.0,
            flight_ps: profile.flight_ps,
            serialization_ps: profile.serialization_ps,
            latency_ps,
            bandwidth_gbps: (bits * 1000) as f64 / interval as f64,
            total_pj: link_fj as f64 / 1000.0,
            total_latency_ps,
        });
    }
    report.total_pj = total_fj as f64 / 1000.0;
    Ok(report)
}
