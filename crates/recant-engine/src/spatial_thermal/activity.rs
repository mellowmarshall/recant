//! Exact forward counters and their normalization for physical simulation.

use crate::gals_exec::Dir;
use crate::spatial_fabric::SpatialRunStats;

/// One island's scheduled edges, including stalls through its final issue.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Duty {
    /// Physical tier, zero at the sink.
    pub tier: u8,
    /// Active cycles plus blocked sends and receives on this local clock.
    pub elapsed_cycles: u64,
    /// Fraction of the forward makespan spent issuing, including scheduled padding.
    pub active: f64,
    /// Fraction of the forward makespan blocked by the fabric.
    pub stalled: f64,
}

/// One SPSC channel in the executor's declaration order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChannelTraffic {
    /// Actual payload width, independent of the host register size.
    pub word_bits: u16,
    /// Exact transferred bits over the entire forward run.
    pub bits: u128,
    /// Bits per second averaged over the common GALS makespan.
    pub bit_rate_bps: f64,
}

/// Measurements from a single forward execution, excluding inverse work.
#[derive(Clone, Debug, PartialEq)]
pub struct Activity {
    /// Original timing, directional conversion and energy ledgers.
    pub run: SpatialRunStats,
    /// Normalized island activity in execution order.
    pub islands: Vec<Duty>,
    /// Payload measurements in physical channel order.
    pub channels: Vec<ChannelTraffic>,
}

impl Activity {
    /// [I] UNCALIBRATED transport plus conversion energy, excluding computation.
    pub fn link_pj(&self) -> f64 {
        self.run.transport_pj + self.run.conversion_pj
    }

    /// Unweighted mean active duty across islands, or zero for an empty set.
    pub fn mean_duty(&self) -> f64 {
        if self.islands.is_empty() {
            return 0.0;
        }
        self.islands.iter().map(|i| i.active).sum::<f64>() / self.islands.len() as f64
    }

    /// Aggregate physical traffic in bits per second, including relay hops.
    pub fn bit_rate_bps(&self) -> f64 {
        self.channels.iter().map(|c| c.bit_rate_bps).sum()
    }
}

pub(super) fn validate_forward(run: &SpatialRunStats) -> Result<(), &'static str> {
    if run.direction != Dir::Forward || run.elapsed_ps == 0 || run.internal_burn != 0 {
        return Err("invalid forward trace");
    }
    if !run.islands.iter().any(|i| i.ticks.active_ticks > 0) {
        return Err("traffic without active islands");
    }
    let energies = [
        run.compute_pj,
        run.transport_pj,
        run.conversion_pj,
        run.total_pj,
    ];
    if energies
        .into_iter()
        .chain(run.islands.iter().map(|i| i.compute_pj))
        .chain(
            run.links
                .iter()
                .flat_map(|l| [l.transport_pj, l.conversion_pj, l.traffic.energy_pj]),
        )
        .any(|pj| !pj.is_finite() || pj < 0.0)
    {
        return Err("invalid GALS energy");
    }
    for island in &run.islands {
        island
            .spec
            .clock
            .validate()
            .map_err(|_| "invalid island clock")?;
    }
    for link in &run.links {
        if link.traffic.words == 0
            || !(1..=link.channel.spec.depth()).contains(&link.traffic.max_occupancy)
        {
            return Err("invalid channel traffic or occupancy");
        }
    }
    Ok(())
}

/// Normalize a completed forward run against its declared tiers and payload
/// widths. Idle islands have zero duty. Reject partial or misaligned ledgers.
pub fn extract(
    run: SpatialRunStats,
    tiers: &[u8],
    widths: &[u16],
) -> Result<Activity, &'static str> {
    validate_forward(&run)?;
    if tiers.len() < 2
        || tiers.len() != run.islands.len()
        || widths.is_empty()
        || widths.len() != run.links.len()
    {
        return Err("invalid forward trace or topology dimensions");
    }
    let mut islands = Vec::with_capacity(tiers.len());
    for (island, &tier) in run.islands.iter().zip(tiers) {
        let t = island.ticks;
        let stalls = t
            .send_stalls
            .checked_add(t.recv_stalls)
            .ok_or("stall overflow")?;
        let elapsed_cycles = t.active_ticks.checked_add(stalls).ok_or("cycle overflow")?;
        let clock = island.spec.clock;
        let elapsed = if elapsed_cycles == 0 {
            0
        } else {
            u128::from(elapsed_cycles) * u128::from(clock.period_ps) + u128::from(clock.phase_ps)
        };
        if elapsed != island.elapsed_ps || elapsed > run.elapsed_ps {
            return Err("inconsistent island elapsed time");
        }
        let ratio = |cycles: u64| {
            (u128::from(cycles) * u128::from(clock.period_ps)) as f64 / run.elapsed_ps as f64
        };
        let active = ratio(t.active_ticks);
        let stalled = ratio(stalls);
        if !(0.0..=1.0).contains(&active)
            || !(0.0..=1.0).contains(&stalled)
            || active + stalled > 1.0 + 1e-12
        {
            return Err("invalid island duty");
        }
        islands.push(Duty {
            tier,
            elapsed_cycles,
            active,
            stalled,
        });
    }
    let mut channels = Vec::with_capacity(widths.len());
    let elapsed_s = run.elapsed_ps as f64 * 1e-12;
    for (link, &word_bits) in run.links.iter().zip(widths) {
        let ch = link.channel;
        if !(1..=64).contains(&word_bits)
            || ch.from.0 >= tiers.len()
            || ch.to.0 >= tiers.len()
            || ch.from.0 == ch.to.0
            || ch.spec.kind() != link.kind
        {
            return Err("invalid channel binding or traffic");
        }
        let bits = u128::from(link.traffic.words) * u128::from(word_bits);
        channels.push(ChannelTraffic {
            word_bits,
            bits,
            bit_rate_bps: bits as f64 / elapsed_s,
        });
    }
    Ok(Activity {
        run,
        islands,
        channels,
    })
}
