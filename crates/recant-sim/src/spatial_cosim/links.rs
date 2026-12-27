use super::model::{ClockArch, IslandNode, LinkKind, SpatialConfig, SpatialLinkChannel, positive};
use crate::wdm_link::{WdmConfig, evaluate_wdm_link};

/// [I] UNCALIBRATED channel metrics at the actual endpoint temperatures.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Signal {
    /// Synchronous wire or vertical bond.
    Synchronous {
        /// Distributed RC Elmore delay in seconds.
        delay_s: f64,
        /// Delay as a phase of the faster clock, degrees.
        skew_deg: f64,
        /// Allowed phase minus delay in degrees.
        margin_deg: f64,
    },
    /// Matched SerDes line with a thermal noise floor.
    Serial {
        /// Nyquist insertion loss, dB.
        loss_db: f64,
        /// Received signal relative to noise, dB.
        snr_db: f64,
        /// SNR in excess of the BER requirement, dB.
        margin_db: f64,
    },
    /// Worst wavelength in a continuously tracked comb.
    Optical {
        /// Total waveguide and component loss, dB.
        loss_db: f64,
        /// Received power above sensitivity at the target BER, dB.
        margin_db: f64,
        /// Estimated bit error probability.
        ber: f64,
    },
}

/// Endpoint totals include local heaters and boundary conversion once.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LinkBudget {
    /// Channel identifier.
    pub id: u32,
    /// Link-specific integrity test.
    pub signal: Signal,
    /// Number of endpoints that change medium.
    pub conversions: u8,
    /// Sum of boundary conversion costs in watts.
    pub conversion_w: f64,
    /// Local TX and RX heater powers, watts.
    pub heaters_w: [f64; 2],
    /// Source and destination dissipation, watts.
    pub endpoint_w: [f64; 2],
    /// Total electrical energy per payload bit, joules.
    pub energy_j_per_bit: f64,
}

impl LinkBudget {
    /// Total heat deposited at both ends, in watts.
    pub fn power_w(&self) -> f64 {
        self.endpoint_w.iter().sum()
    }
}

/// [I] UNCALIBRATED bends cost 0.02 dB each in addition to the mux.
pub(crate) fn wdm_config(link: &SpatialLinkChannel) -> WdmConfig {
    let mut cfg = WdmConfig {
        num_channels: link.lanes as usize,
        bit_rate_hz: link.bit_rate() / f64::from(link.lanes),
        length_mm: link.length_um * 1e-3,
        crossings: link.crossings,
        delta_t_k: 0.0,
        ..Default::default()
    };
    cfg.mux_loss_db += 0.02 * f64::from(link.bends);
    cfg
}

/// [I] UNCALIBRATED per-lane Cu line with a 35 Ω driver, 8 fF load,
/// 0.08 Ω/µm wire and 0.2 fF/µm line capacitance. In the vertical path
/// pads and TSV bundles share current across each type of contact.
fn rc(link: &SpatialLinkChannel, copper: f64) -> (f64, f64) {
    let (r, cap) = if link.kind == LinkKind::HybridBond {
        let per_lane = |n: u32| f64::from(n) / f64::from(link.lanes);
        let pads = per_lane(link.cu_bumps);
        let vias = per_lane(link.tsvs);
        let parallel = |n: f64, ohm: f64| if n > 0.0 { ohm / n } else { 0.0 };
        (
            parallel(pads, 0.02) + parallel(vias, 0.1) + 0.002 * link.length_um,
            pads * 2e-15 + vias * 30e-15 + 0.1e-15 * link.length_um,
        )
    } else {
        (0.08 * link.length_um, 0.2e-15 * link.length_um)
    };
    let load = 8e-15;
    let delay = 35.0 * (cap + load) + copper * r * (0.5 * cap + load);
    (delay, cap + load)
}

/// Each continuously tuned bank sees its own local junction. Use the
/// right derivative of absolute detuning at fabrication trim.
pub(crate) fn tracking(cfg: &WdmConfig, delta: f64) -> (f64, f64) {
    (
        0.5 * cfg.heater_power_w(delta.abs()).1,
        0.5 * cfg.heater_power_w(1.0).1 * delta.signum(),
    )
}

/// Every end whose native domain differs from the channel needs one bridge.
/// Thermal tracking uses absolute excursion from a fixed fabrication trim,
/// with half of the two-bank tuning coefficient at each local junction.
/// Native optical traffic bypasses the electrical modulator and receiver.
/// The SerDes estimate uses a 1 mW launch and kTB matched noise at RX.
/// The SNR threshold is the BER proxy. Wire and pad switching use a 1/4
/// charging probability for independent equiprobable bits.
pub(crate) fn evaluate(
    link: &SpatialLinkChannel,
    nodes: [&IslandNode; 2],
    temps: [f64; 2],
    c: &SpatialConfig,
) -> Result<(LinkBudget, [f64; 2]), &'static str> {
    let optical = link.kind == LinkKind::OpticalWdm;
    let bridges = nodes.map(|node| u8::from((node.arch == ClockArch::OpticalMzi) != optical));
    let bits = link.bit_rate();
    let conversions = bridges[0] + bridges[1];
    let mut endpoint_w = bridges.map(|n| f64::from(n) * c.conversion_j_per_bit * bits);
    let conversion_w = endpoint_w.iter().sum();
    let mut heaters_w = [0.0; 2];
    let mut slopes = [0.0; 2];
    let copper = c.copper(temps[0].midpoint(temps[1]));
    let signal = match link.kind {
        LinkKind::SyncWire | LinkKind::HybridBond => {
            let (delay_s, cap) = rc(link, copper);
            let skew_deg = 360.0 * delay_s * nodes[0].frequency_hz.max(nodes[1].frequency_hz);
            if !positive(skew_deg) {
                return Err("invalid RC phase");
            }
            let dynamic = 0.25 * cap * c.vdd_v.powi(2) * bits;
            for p in &mut endpoint_w {
                *p += dynamic * 0.5;
            }
            Signal::Synchronous {
                delay_s,
                skew_deg,
                margin_deg: c.max_skew_deg - skew_deg,
            }
        }
        LinkKind::SerDes => {
            let bandwidth = bits / (2.0 * f64::from(link.lanes));
            let ghz = bandwidth * 1e-9;
            let loss_db = link.length_um * 1e-3 * (0.15 * (copper * ghz).sqrt() + 0.02 * ghz);
            let noise_w = 1.380_649e-23 * (temps[1] + 273.15) * bandwidth;
            let snr_db = 10.0 * (0.001 / noise_w).log10() - loss_db;
            let margin_db = snr_db - c.min_snr_db;
            if !margin_db.is_finite() {
                return Err("invalid SerDes noise or loss");
            }
            let active_w = bits * (1.5 + 0.05 * ghz) * 1e-12;
            endpoint_w[0] += 0.6 * active_w;
            endpoint_w[1] += 0.4 * active_w;
            Signal::Serial {
                loss_db,
                snr_db,
                margin_db,
            }
        }
        LinkKind::OpticalWdm => {
            let cfg = wdm_config(link);
            let wdm = evaluate_wdm_link(&cfg)?;
            endpoint_w[0] += wdm.p_pump_elec_w;
            let electronics = [wdm.energy.e_mod_j_per_bit, wdm.energy.e_rx_j_per_bit];
            for i in 0..2 {
                let delta = temps[i] - c.t_ref_c;
                (heaters_w[i], slopes[i]) = tracking(&cfg, delta);
                endpoint_w[i] += heaters_w[i] + f64::from(bridges[i]) * electronics[i] * bits;
            }
            Signal::Optical {
                loss_db: wdm.loss_db,
                margin_db: wdm.receiver.link_margin_db,
                ber: wdm.receiver.ber,
            }
        }
    };
    let energy_j_per_bit = (endpoint_w[0] + endpoint_w[1]) / bits;
    if !positive(energy_j_per_bit) || !positive(endpoint_w[0] + endpoint_w[1]) {
        return Err("invalid link power or energy");
    }
    Ok((
        LinkBudget {
            id: link.id,
            signal,
            conversions,
            conversion_w,
            heaters_w,
            endpoint_w,
            energy_j_per_bit,
        },
        slopes,
    ))
}
