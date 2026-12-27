#![doc = "Design rules and analytical electrical/optical parameters for 4-link spatial interconnects ([I] UNCALIBRATED)."]

use super::types::SpatialLinkError;

/// Physical design rules and analytical parasitic parameters (`[I] UNCALIBRATED`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpatialLinkRules {
    /// Die width in µm.
    pub die_width_um: f64,
    /// Die height in µm.
    pub die_height_um: f64,
    /// Number of stacked silicon tiers (`>= 1`).
    pub tier_count: u8,
    /// Silicon tier thickness per vertical hop in µm.
    pub tier_thickness_um: f64,
    /// M5/M6 synchronous wire sheet resistance in Ω/□.
    pub wire_sheet_r_ohm_per_sq: f64,
    /// Default M5/M6 synchronous wire width in µm.
    pub wire_width_um: f64,
    /// M5/M6 wire fringe and coupling capacitance in fF/µm.
    pub wire_cap_ff_per_um: f64,
    /// M5-M6 via resistance in Ω.
    pub wire_via_r_ohm: f64,
    /// Synchronous wire receiver load capacitance in fF.
    pub wire_load_cap_ff: f64,
    /// Minimum edge-to-edge synchronous wire routing clearance in µm.
    pub wire_min_spacing_um: f64,
    /// Maximum synchronous wire Elmore delay budget in ps.
    pub wire_max_elmore_ps: f64,
    /// Nominal switching voltage in V for capacitive energy estimates.
    pub wire_vdd_v: f64,
    /// Minimum 3D Cu-Cu hybrid-bond micro-bump pitch in µm.
    pub hybrid_min_pitch_um: f64,
    /// Default TSV diameter in µm.
    pub hybrid_tsv_diameter_um: f64,
    /// Minimum TSV Keep-Out Zone clearance from islands and optical guides in µm.
    pub hybrid_koz_um: f64,
    /// Cu-Cu micro-bump interface resistance per tier hop in Ω.
    pub hybrid_bump_r_ohm: f64,
    /// Vertical TSV resistance per µm of tier thickness in Ω/µm.
    pub hybrid_tsv_r_ohm_per_um: f64,
    /// Micro-bump pad capacitance per tier hop in fF.
    pub hybrid_bump_c_ff: f64,
    /// Vertical TSV liner capacitance per µm in fF/µm.
    pub hybrid_tsv_c_ff_per_um: f64,
    /// Receiver load capacitance after a 3D hybrid-bond stack in fF.
    pub hybrid_load_cap_ff: f64,
    /// Center-to-center SerDes differential lane pitch in µm.
    pub serdes_lane_pitch_um: f64,
    /// Minimum inter-lane SerDes shield clearance in µm.
    pub serdes_shield_spacing_um: f64,
    /// Maximum intra-pair differential length skew `|L_p - L_n|` in µm.
    pub serdes_max_skew_um: f64,
    /// Differential trace resistance per µm in Ω/µm.
    pub serdes_r_ohm_per_um: f64,
    /// Differential trace capacitance per µm in fF/µm.
    pub serdes_c_ff_per_um: f64,
    /// Single-leg matched termination resistance in Ω.
    pub serdes_term_r_ohm: f64,
    /// High-speed SerDes channel loss in dB/mm.
    pub serdes_loss_db_per_mm: f64,
    /// SerDes transceiver energy in pJ/bit.
    pub serdes_tx_rx_pj_per_bit: f64,
    /// Electrical propagation delay in ps/mm.
    pub serdes_propagation_ps_per_mm: f64,
    /// Minimum silicon-photonic waveguide bend radius in µm.
    pub wdm_min_bend_radius_um: f64,
    /// Minimum parallel waveguide centerline separation in µm.
    pub wdm_min_waveguide_spacing_um: f64,
    /// Minimum waveguide-to-metal keepout clearance in µm.
    pub wdm_metal_keepout_um: f64,
    /// Microring resonator endpoint keepout halo radius in µm.
    pub wdm_mrr_keepout_um: f64,
    /// Waveguide propagation loss in dB/cm.
    pub wdm_loss_db_per_cm: f64,
    /// Loss per 90-degree photonic bend in dB.
    pub wdm_bend_loss_db: f64,
    /// Loss per orthogonal waveguide crossing in dB.
    pub wdm_crossing_loss_db: f64,
    /// Loss per optical coupler in dB.
    pub wdm_coupler_loss_db: f64,
    /// Baseline photonic TX/RX energy in pJ/bit before loss scaling.
    pub wdm_tx_rx_pj_per_bit: f64,
    /// Silicon waveguide group delay in ps/mm.
    pub wdm_group_delay_ps_per_mm: f64,
    /// MRR driver electrical resistance in Ω.
    pub wdm_modulator_r_ohm: f64,
    /// MRR diode junction capacitance in fF.
    pub wdm_modulator_c_ff: f64,
}

impl Default for SpatialLinkRules {
    fn default() -> Self {
        Self {
            die_width_um: 1200.0,
            die_height_um: 900.0,
            tier_count: 2,
            tier_thickness_um: 10.0,
            wire_sheet_r_ohm_per_sq: 0.432,
            wire_width_um: 0.12,
            wire_cap_ff_per_um: 0.22,
            wire_via_r_ohm: 11.8,
            wire_load_cap_ff: 10.0,
            wire_min_spacing_um: 2.0,
            wire_max_elmore_ps: 250.0,
            wire_vdd_v: 0.65,
            hybrid_min_pitch_um: 2.0,
            hybrid_tsv_diameter_um: 1.0,
            hybrid_koz_um: 5.0,
            hybrid_bump_r_ohm: 0.35,
            hybrid_tsv_r_ohm_per_um: 0.08,
            hybrid_bump_c_ff: 1.5,
            hybrid_tsv_c_ff_per_um: 0.35,
            hybrid_load_cap_ff: 4.0,
            serdes_lane_pitch_um: 10.0,
            serdes_shield_spacing_um: 4.0,
            serdes_max_skew_um: 2.0,
            serdes_r_ohm_per_um: 0.15,
            serdes_c_ff_per_um: 0.12,
            serdes_term_r_ohm: 50.0,
            serdes_loss_db_per_mm: 0.85,
            serdes_tx_rx_pj_per_bit: 0.50,
            serdes_propagation_ps_per_mm: 6.8,
            wdm_min_bend_radius_um: 10.0,
            wdm_min_waveguide_spacing_um: 5.0,
            wdm_metal_keepout_um: 15.0,
            wdm_mrr_keepout_um: 15.0,
            wdm_loss_db_per_cm: 1.5,
            wdm_bend_loss_db: 0.02,
            wdm_crossing_loss_db: 0.05,
            wdm_coupler_loss_db: 0.50,
            wdm_tx_rx_pj_per_bit: 0.12,
            wdm_group_delay_ps_per_mm: 14.0,
            wdm_modulator_r_ohm: 45.0,
            wdm_modulator_c_ff: 18.0,
        }
    }
}

impl SpatialLinkRules {
    /// Validate that all rules and physical parameters are finite and strictly positive.
    pub fn validate(&self) -> Result<(), SpatialLinkError> {
        let positive = [
            self.die_width_um,
            self.die_height_um,
            self.tier_thickness_um,
            self.wire_sheet_r_ohm_per_sq,
            self.wire_width_um,
            self.wire_cap_ff_per_um,
            self.wire_via_r_ohm,
            self.wire_load_cap_ff,
            self.wire_min_spacing_um,
            self.wire_max_elmore_ps,
            self.wire_vdd_v,
            self.hybrid_min_pitch_um,
            self.hybrid_tsv_diameter_um,
            self.hybrid_koz_um,
            self.hybrid_bump_r_ohm,
            self.hybrid_tsv_r_ohm_per_um,
            self.hybrid_bump_c_ff,
            self.hybrid_tsv_c_ff_per_um,
            self.hybrid_load_cap_ff,
            self.serdes_lane_pitch_um,
            self.serdes_shield_spacing_um,
            self.serdes_max_skew_um,
            self.serdes_r_ohm_per_um,
            self.serdes_c_ff_per_um,
            self.serdes_term_r_ohm,
            self.serdes_loss_db_per_mm,
            self.serdes_tx_rx_pj_per_bit,
            self.serdes_propagation_ps_per_mm,
            self.wdm_min_bend_radius_um,
            self.wdm_min_waveguide_spacing_um,
            self.wdm_metal_keepout_um,
            self.wdm_mrr_keepout_um,
            self.wdm_loss_db_per_cm,
            self.wdm_bend_loss_db,
            self.wdm_crossing_loss_db,
            self.wdm_coupler_loss_db,
            self.wdm_tx_rx_pj_per_bit,
            self.wdm_group_delay_ps_per_mm,
            self.wdm_modulator_r_ohm,
            self.wdm_modulator_c_ff,
        ];
        if self.tier_count == 0
            || positive.iter().any(|v| !v.is_finite() || *v <= 0.0)
            || self.hybrid_tsv_diameter_um >= self.hybrid_min_pitch_um
            || self.serdes_lane_pitch_um <= self.serdes_shield_spacing_um
        {
            return Err(SpatialLinkError::Invalid(
                "invalid spatial link design rules or physical parameters".into(),
            ));
        }
        Ok(())
    }
}
