//! `[I]` UNCALIBRATED Kerr soliton microcomb and microring WDM link.
//!
//! Equal-power OOK carriers share one pump. Use the worst in-comb
//! crosstalk and flatness penalty for all channels. Temperature tracking
//! cancels the resonance shift continuously. Distances and wavelengths
//! carry explicit unit suffixes. Other quantities use SI base units.

mod energy;
mod mrr;
mod receiver;

use crate::optical_budget::{MAX_SYMBOL_RATE_HZ, MAX_TOTAL_LOSS_DB};
pub use energy::EnergyMetrics;
pub use mrr::MrrMetrics;
pub use receiver::ReceiverMetrics;

/// Link parameters for one steady-state operating point.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WdmConfig {
    /// Number of comb lines carrying data, 1 to 64.
    pub num_channels: usize,
    /// OOK bit rate per carrier, hertz. Noise bandwidth is 0.7 times this rate.
    pub bit_rate_hz: f64,
    /// Optical pump power incident on the comb, watts.
    pub p_pump_opt_w: f64,
    /// Pump electrical-to-optical efficiency.
    pub wall_plug_eff: f64,
    /// Fraction of pump power converted into usable comb lines.
    pub comb_conversion_eff: f64,
    /// Worst-channel deficit relative to an even split, dB.
    pub flatness_penalty_db: f64,
    /// Centre wavelength, nanometres.
    pub lambda_center_nm: f64,
    /// Loaded ring quality factor.
    pub q_mrr: f64,
    /// Free spectral range shared by all channels, nanometres.
    pub fsr_nm: f64,
    /// Resonance shift per kelvin, nanometres.
    pub dlambda_dt_nm_per_k: f64,
    /// Absolute thermal excursion, kelvin.
    pub delta_t_k: f64,
    /// Heater power to tune one ring across one FSR, watts.
    pub heater_power_per_fsr_w: f64,
    /// Optical path length, millimetres.
    pub length_mm: f64,
    /// Loss per edge coupler, dB.
    pub coupler_loss_db: f64,
    /// Multiplexer loss, dB.
    pub mux_loss_db: f64,
    /// Demultiplexer loss, dB.
    pub demux_loss_db: f64,
    /// Modulator insertion loss, dB.
    pub mod_il_db: f64,
    /// Propagation loss per centimetre, dB.
    pub waveguide_loss_db_per_cm: f64,
    /// Crossings on the optical path.
    pub crossings: u32,
    /// Loss per crossing, dB.
    pub crossing_loss_db: f64,
    /// Mark-to-space extinction ratio, dB.
    pub er_db: f64,
    /// Photodiode responsivity, amperes per watt.
    pub resp_a_per_w: f64,
    /// Photodiode dark current, amperes.
    pub i_dark_a: f64,
    /// TIA input current noise density, amperes per square root hertz.
    pub tia_noise_a_per_sqrt_hz: f64,
    /// Requested bit error probability, strictly between 0 and 0.5.
    pub target_ber: f64,
    /// Switched modulator capacitance, farads.
    pub c_mod_f: f64,
    /// Modulator peak-to-peak swing, volts.
    pub v_pp: f64,
    /// Receiver electronics power per channel, watts.
    pub p_rx_elec_per_ch_w: f64,
    /// Length-independent copper driver and receiver cost, J/bit.
    pub e_elec_fixed_j_per_bit: f64,
    /// Incremental copper wire and repeater cost, J/bit/mm.
    pub e_elec_j_per_bit_per_mm: f64,
}

impl Default for WdmConfig {
    /// `[I]` Analytical 1550 nm silicon photonics link with a 20 mW optical pump.
    fn default() -> Self {
        Self {
            num_channels: 16,
            bit_rate_hz: 16e9,
            p_pump_opt_w: 20e-3,
            wall_plug_eff: 0.25,
            comb_conversion_eff: 0.15,
            flatness_penalty_db: 1.0,
            lambda_center_nm: 1550.0,
            q_mrr: 14000.0,
            fsr_nm: 20.0,
            dlambda_dt_nm_per_k: 0.08,
            delta_t_k: 30.0,
            heater_power_per_fsr_w: 12e-3,
            length_mm: 10.0,
            coupler_loss_db: 1.25,
            mux_loss_db: 0.8,
            demux_loss_db: 0.8,
            mod_il_db: 2.0,
            waveguide_loss_db_per_cm: 2.0,
            crossings: 4,
            crossing_loss_db: 0.05,
            er_db: 10.0,
            resp_a_per_w: 0.8,
            i_dark_a: 1e-8,
            tia_noise_a_per_sqrt_hz: 15e-12,
            target_ber: 1e-12,
            c_mod_f: 25e-15,
            v_pp: 0.8,
            p_rx_elec_per_ch_w: 1.6e-3,
            e_elec_fixed_j_per_bit: 50e-15,
            e_elec_j_per_bit_per_mm: 75e-15,
        }
    }
}

impl WdmConfig {
    /// Validate the supported source, line, device and receiver ranges.
    pub fn validate(&self) -> Result<(), &'static str> {
        if !(1..=64).contains(&self.num_channels)
            || !(1.0..=MAX_SYMBOL_RATE_HZ).contains(&self.bit_rate_hz)
            || !(self.wall_plug_eff > 0.0 && self.wall_plug_eff <= 1.0)
            || !(self.comb_conversion_eff > 0.0 && self.comb_conversion_eff <= 1.0)
            || !(self.target_ber > 0.0 && self.target_ber < 0.5)
            || self.flatness_penalty_db > MAX_TOTAL_LOSS_DB
            || self.er_db > MAX_TOTAL_LOSS_DB
        {
            return Err("invalid comb, extinction ratio or target BER");
        }
        if ![
            self.p_pump_opt_w,
            self.lambda_center_nm,
            self.q_mrr,
            self.fsr_nm,
            self.er_db,
            self.resp_a_per_w,
            self.c_mod_f,
            self.v_pp,
            self.e_elec_j_per_bit_per_mm,
        ]
        .iter()
        .all(|&v| v.is_normal() && v > 0.0)
        {
            return Err("expected a positive finite WDM parameter");
        }
        if ![
            self.flatness_penalty_db,
            self.dlambda_dt_nm_per_k,
            self.delta_t_k,
            self.heater_power_per_fsr_w,
            self.length_mm,
            self.coupler_loss_db,
            self.mux_loss_db,
            self.demux_loss_db,
            self.mod_il_db,
            self.waveguide_loss_db_per_cm,
            self.crossing_loss_db,
            self.i_dark_a,
            self.tia_noise_a_per_sqrt_hz,
            self.p_rx_elec_per_ch_w,
            self.e_elec_fixed_j_per_bit,
        ]
        .iter()
        .all(|&v| v.is_finite() && v >= 0.0)
        {
            return Err("expected a nonnegative finite WDM parameter");
        }
        Ok(())
    }
}

/// `[I]` Worst-channel power budget with aggregate throughput and energy.
#[derive(Debug, Clone, PartialEq)]
pub struct WdmMetrics {
    /// Total electrical pump power, watts.
    pub p_pump_elec_w: f64,
    /// Launch power per carrier, watts.
    pub p_tx_ch_w: f64,
    /// Total optical path loss, dB, excluding the launch flatness penalty.
    pub loss_db: f64,
    /// Average received power per carrier, watts.
    pub p_rx_avg_w: f64,
    /// Aggregate raw bit rate, Gbit/s.
    pub agg_bw_gbps: f64,
    /// Ring linewidth, adjacent interference and tracking.
    pub mrr: MrrMetrics,
    /// Eye opening, noise, BER and sensitivity.
    pub receiver: ReceiverMetrics,
    /// Fixed-pump and sensitivity-tracking comparisons.
    pub energy: EnergyMetrics,
}

/// Evaluate a link, retaining negative margins when the given pump falls
/// short. An unattainable BER at infinite power is an error.
pub fn evaluate_wdm_link(cfg: &WdmConfig) -> Result<WdmMetrics, &'static str> {
    cfg.validate()?;
    let mrr = mrr::evaluate(cfg)?;
    let n = cfg.num_channels as f64;
    let p_pump_elec_w = cfg.p_pump_opt_w / cfg.wall_plug_eff;
    let p_tx_ch_w = (cfg.p_pump_opt_w * cfg.comb_conversion_eff / n)
        * 10.0_f64.powf(-cfg.flatness_penalty_db / 10.0);
    let fixed_loss = 2.0 * cfg.coupler_loss_db
        + cfg.mux_loss_db
        + cfg.demux_loss_db
        + cfg.mod_il_db
        + f64::from(cfg.crossings) * cfg.crossing_loss_db;
    let loss_db = fixed_loss + cfg.waveguide_loss_db_per_cm * (cfg.length_mm / 10.0);
    if !loss_db.is_finite() || loss_db > MAX_TOTAL_LOSS_DB {
        return Err("WDM path exceeds loss budget");
    }
    let p_rx_avg_w = p_tx_ch_w * 10.0_f64.powf(-loss_db / 10.0);
    if !p_pump_elec_w.is_finite() || !p_rx_avg_w.is_normal() || p_rx_avg_w > p_tx_ch_w {
        return Err("invalid optical power");
    }
    let receiver = receiver::evaluate(cfg, p_rx_avg_w, mrr.xtalk_frac)?;
    let energy = energy::evaluate(
        cfg,
        p_pump_elec_w,
        mrr.p_heater_total_w,
        receiver.p_rx_req_w,
        fixed_loss,
    )?;
    Ok(WdmMetrics {
        p_pump_elec_w,
        p_tx_ch_w,
        loss_db,
        p_rx_avg_w,
        agg_bw_gbps: n * cfg.bit_rate_hz / 1e9,
        mrr,
        receiver,
        energy,
    })
}

/// A point in the channel-count, length and temperature sweep.
#[derive(Debug, Clone, PartialEq)]
pub struct WdmPoint {
    /// Complete operating point.
    pub config: WdmConfig,
    /// Receiver, optical and energy budgets.
    pub metrics: WdmMetrics,
}

/// `[I]` Deterministic 4 × 4 × 3 breakeven grid, temperature varying fastest.
pub fn sweep_wdm_link() -> Result<Vec<WdmPoint>, &'static str> {
    let mut points = Vec::with_capacity(48);
    for num_channels in [4, 8, 16, 32] {
        for length_mm in [1.0, 5.0, 10.0, 20.0] {
            for delta_t_k in [0.0, 30.0, 60.0] {
                let config = WdmConfig {
                    num_channels,
                    length_mm,
                    delta_t_k,
                    ..Default::default()
                };
                points.push(WdmPoint {
                    config,
                    metrics: evaluate_wdm_link(&config)?,
                });
            }
        }
    }
    Ok(points)
}
