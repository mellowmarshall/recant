//! [I] UNCALIBRATED spatial floorplan, thermal feedback and signoff.

use super::{Activity, activity::validate_forward};
use crate::{hetero_bridge::IslandTech, spatial_fabric::SpatialLinkKind};
use recant_sim::spatial_cosim::{
    ClockArch, IslandNode, LinkKind, SignoffVerdict, SpatialConfig, SpatialLinkChannel,
    SpatialSimTopology, Violation,
    links::Signal,
    solve,
    solver::{SweepAxis, sweep_headroom},
    transient_step,
};

/// [I] UNCALIBRATED square islands placed in rows on each die.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Floorplan {
    /// Process, sink ambient and acceptance thresholds.
    pub config: SpatialConfig,
    /// Footprint per island in square millimetres.
    pub area_mm2: f64,
    /// Centre-to-centre spacing on the same tier in micrometres.
    pub pitch_um: f64,
    /// Extra watts per island for thermal stress experiments.
    pub fixed_w: f64,
}

impl Default for Floorplan {
    fn default() -> Self {
        Self {
            config: SpatialConfig::default(),
            area_mm2: 1.0,
            pitch_um: 1200.0,
            fixed_w: 0.0,
        }
    }
}

/// Map the actual timed endpoints and clocks. The GALS pJ ledger is an
/// independent estimate. The simulator prices traffic once at its measured
/// payload rate, including endpoint conversion and local MRR heater trim.
pub fn topology(a: &Activity, floor: Floorplan) -> Result<SpatialSimTopology, &'static str> {
    validate_forward(&a.run)?;
    if !floor.area_mm2.is_normal()
        || floor.area_mm2 <= 0.0
        || !(3.0 * floor.pitch_um).is_finite()
        || floor.pitch_um < 1000.0 * floor.area_mm2.sqrt()
        || a.run.islands.len() != a.islands.len()
        || a.run.links.len() != a.channels.len()
        || a.channels.is_empty()
    {
        return Err("invalid floorplan or trace dimensions");
    }
    let mut t = SpatialSimTopology {
        config: floor.config,
        ..Default::default()
    };
    let mut slots = [0usize; 2];
    let fabric = a.run.links[0].kind;
    for (i, (island, duty)) in a.run.islands.iter().zip(&a.islands).enumerate() {
        let tier = duty.tier;
        if tier > 1 || (fabric != SpatialLinkKind::HybridBond && tier != 0) {
            return Err("invalid die tier");
        }
        let slot = &mut slots[usize::from(tier)];
        let arch = match island.spec.tech {
            IslandTech::Adiabatic2Lal => ClockArch::TwoLal,
            IslandTech::AdiabaticS2Lal => ClockArch::S2Lal,
            IslandTech::PhotonicMzi => ClockArch::OpticalMzi,
        };
        t.islands.push(IslandNode {
            id: u32::try_from(i).map_err(|_| "too many islands")?,
            name: island.spec.name.clone(),
            tier,
            x_um: (*slot % 4) as f64 * floor.pitch_um,
            y_um: (*slot / 4) as f64 * floor.pitch_um,
            area_mm2: floor.area_mm2,
            arch,
            frequency_hz: 1e12 / island.spec.clock.period_ps as f64,
            capacitance_f: 20e-12,
            activity: duty.active,
            fixed_w: floor.fixed_w,
            leak_ref_w: 0.02,
            t_max_c: Some(105.0),
        });
        *slot += 1;
    }
    let mut eo_events = 0u128;
    let mut oe_events = 0u128;
    for (i, (link, traffic)) in a.run.links.iter().zip(&a.channels).enumerate() {
        if !(1..=64).contains(&traffic.word_bits) {
            return Err("invalid payload width");
        }
        let ch = link.channel;
        let src = t.islands.get(ch.from.0).ok_or("unknown source")?;
        let dst = t.islands.get(ch.to.0).ok_or("unknown destination")?;
        if link.kind != fabric || ch.spec.kind() != fabric {
            return Err("inconsistent fabric");
        }
        let physical_lanes = u32::try_from(ch.spec.lanes()).map_err(|_| "lane count overflow")?;
        let (kind, lanes) = match fabric {
            SpatialLinkKind::SyncWire => (LinkKind::SyncWire, u32::from(traffic.word_bits)),
            SpatialLinkKind::SerDes => (LinkKind::SerDes, 4),
            SpatialLinkKind::HybridBond => (LinkKind::HybridBond, physical_lanes),
            SpatialLinkKind::OpticalWdm => (LinkKind::OpticalWdm, physical_lanes),
        };
        let src_optical = src.arch == ClockArch::OpticalMzi;
        let dst_optical = dst.arch == ClockArch::OpticalMzi;
        let (eo, oe) = if kind == LinkKind::OpticalWdm {
            (!src_optical, !dst_optical)
        } else {
            (dst_optical, src_optical)
        };
        let words = link.traffic.words;
        if (link.eo_events, link.oe_events) != (u64::from(eo) * words, u64::from(oe) * words) {
            return Err("physical conversion count differs from GALS");
        }
        eo_events += u128::from(link.eo_events);
        oe_events += u128::from(link.oe_events);
        let bond = kind == LinkKind::HybridBond;
        let dx = (src.x_um - dst.x_um).abs();
        let dy = (src.y_um - dst.y_um).abs();
        let word_bits = u32::from(traffic.word_bits);
        t.links.push(SpatialLinkChannel {
            id: u32::try_from(i).map_err(|_| "too many channels")?,
            name: format!("c{i}"),
            src: src.id,
            dst: dst.id,
            kind,
            length_um: dx + dy + if bond { 50.0 } else { 0.0 },
            lanes,
            word_bits,
            words_per_sec: traffic.bit_rate_bps / f64::from(word_bits),
            bends: u32::from(kind == LinkKind::OpticalWdm && dx > 0.0 && dy > 0.0),
            crossings: 0,
            tsvs: if bond { lanes / 2 } else { 0 },
            cu_bumps: if bond { lanes } else { 0 },
        });
    }
    if (eo_events, oe_events) != (a.run.eo_events, a.run.oe_events) {
        return Err("inconsistent GALS conversion totals");
    }
    t.validate()?;
    Ok(t)
}

/// Primary failure in descending severity. All simultaneous violations survive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Every margin met.
    Pass,
    /// A junction exceeded its local limit.
    ThermalFail,
    /// A resonant clock fell below its Q threshold.
    ClockQFail,
    /// A signal missed its phase, BER or optical budget.
    LinkBudgetFail,
    /// The solver could not establish a stable operating point.
    Runaway,
}

fn classify(issues: &[Violation]) -> Verdict {
    if issues
        .iter()
        .any(|v| matches!(v, Violation::ThermalRunaway(_)))
    {
        Verdict::Runaway
    } else if issues.iter().any(|v| matches!(v, Violation::Junction(_))) {
        Verdict::ThermalFail
    } else if issues.iter().any(|v| matches!(v, Violation::ClockQ(_))) {
        Verdict::ClockQFail
    } else if issues.is_empty() {
        Verdict::Pass
    } else {
        Verdict::LinkBudgetFail
    }
}

/// [I] UNCALIBRATED measurements at a stable operating point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metrics {
    /// Hottest junction in degrees Celsius.
    pub peak_temp_c: f64,
    /// Total equilibrium power in watts.
    pub total_power_w: f64,
    /// Power of all channels, including interfaces and heaters, in watts.
    pub link_power_w: f64,
    /// Both banks of temperature-tracking rings, in watts.
    pub heater_power_w: f64,
    /// Self-heating multiplier relative to uniform ambient.
    pub coupled_over_decoupled_ratio: f64,
    /// Smallest loaded quality factor.
    pub min_clock_q: f64,
    /// Minimum Q minus the configured limit.
    pub clock_q_margin: f64,
    /// Minimum phase margin in degrees for wires and bonds, dB otherwise.
    pub worst_link_margin: f64,
    /// Coupled power times the squared forward makespan, in joule seconds.
    pub edp_j_s: f64,
}

/// [I] UNCALIBRATED physical signoff preserving the solver's failure evidence.
#[derive(Clone, Debug, PartialEq)]
pub struct Signoff {
    /// Primary verdict.
    pub verdict: Verdict,
    /// All concurrent violations with physical IDs.
    pub violations: Vec<Violation>,
    /// Uniform ambient power in watts, even on runaway.
    pub decoupled_power_w: f64,
    /// Additional ambient kelvin before first signoff failure, zero on failure.
    pub ambient_headroom_k: f64,
    /// Never fabricate an equilibrium on runaway.
    pub metrics: Option<Metrics>,
}

/// As in recant-energy's spatial yield model, take a short implicit step
/// from uniform ambient and require exactly unchanged junction temperatures.
fn isothermal(t: &SpatialSimTopology) -> Result<f64, &'static str> {
    let mut cold = t.clone();
    cold.config.t_runaway_c = f64::MAX;
    let ambient = cold.config.ambient_c;
    let initial = vec![ambient; cold.islands.len()];
    let point = transient_step(&cold, &initial, 1e-24)?
        .point
        .ok_or("no ambient reference")?;
    let power = point.power_w();
    if point.islands.iter().any(|p| p.junction_c != ambient) || !power.is_normal() || power <= 0.0 {
        return Err("invalid isothermal power");
    }
    Ok(power)
}

/// Solve the coupled and isothermal cases. Sweep the passing ambient branch
/// to the first physical failure, including signal and clock limits.
pub fn signoff(a: &Activity, floor: Floorplan) -> Result<Signoff, &'static str> {
    let t = topology(a, floor)?;
    let simulation = solve(&t)?;
    let violations = match simulation.verdict {
        SignoffVerdict::Pass => vec![],
        SignoffVerdict::Fail(v) => v,
    };
    let verdict = classify(&violations);
    let decoupled_power_w = isothermal(&t)?;
    let ambient_headroom_k = if verdict == Verdict::Pass {
        let bracket = sweep_headroom(&t, SweepAxis::AmbientC, t.config.t_runaway_c)?;
        bracket.last_pass - bracket.baseline
    } else {
        0.0
    };
    let metrics = if let Some(p) = simulation.point {
        let min_clock_q = p
            .islands
            .iter()
            .map(|i| i.q)
            .reduce(f64::min)
            .ok_or("no clock")?;
        let worst_link_margin = p
            .links
            .iter()
            .map(|l| match l.signal {
                Signal::Synchronous { margin_deg, .. } => margin_deg,
                Signal::Serial { margin_db, .. } | Signal::Optical { margin_db, .. } => margin_db,
            })
            .reduce(f64::min)
            .ok_or("no signal")?;
        let total_power_w = p.power_w();
        let edp_j_s = total_power_w * (a.run.elapsed_ps as f64 * 1e-12).powi(2);
        let coupled_over_decoupled_ratio = total_power_w / decoupled_power_w;
        if !edp_j_s.is_finite() || !coupled_over_decoupled_ratio.is_finite() {
            return Err("non-finite energy or amplification");
        }
        Some(Metrics {
            peak_temp_c: p
                .islands
                .iter()
                .map(|i| i.junction_c)
                .reduce(f64::max)
                .ok_or("no junction")?,
            total_power_w,
            link_power_w: p.links.iter().map(|b| b.power_w()).sum(),
            heater_power_w: p.links.iter().flat_map(|b| b.heaters_w).sum(),
            coupled_over_decoupled_ratio,
            min_clock_q,
            clock_q_margin: min_clock_q - t.config.min_q,
            worst_link_margin,
            edp_j_s,
        })
    } else if verdict == Verdict::Runaway {
        None
    } else {
        return Err("missing physical operating point");
    };
    Ok(Signoff {
        verdict,
        violations,
        decoupled_power_w,
        ambient_headroom_k,
        metrics,
    })
}
