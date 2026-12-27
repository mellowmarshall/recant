use std::collections::{BTreeMap, BTreeSet};

/// Local power clock or optical control plane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClockArch {
    /// Two-level adiabatic logic.
    TwoLal,
    /// Split-level adiabatic logic.
    S2Lal,
    /// Rotary traveling-wave oscillator.
    Rtwo,
    /// Mach-Zehnder mesh with a resonant electrical control clock.
    OpticalMzi,
}

impl ClockArch {
    /// Edition 2028 spelling.
    pub fn key(self) -> &'static str {
        match self {
            Self::TwoLal => "2lal",
            Self::S2Lal => "s2lal",
            Self::Rtwo => "rtwo",
            Self::OpticalMzi => "optical",
        }
    }
}

/// Square island. Coordinates refer to the centre of the footprint.
#[derive(Clone, Debug, PartialEq)]
pub struct IslandNode {
    /// Stable identifier independent of input order.
    pub id: u32,
    /// Unique nonempty name.
    pub name: String,
    /// Zero at the sink, increasing upwards.
    pub tier: u8,
    /// Horizontal position in micrometres.
    pub x_um: f64,
    /// Vertical position within the plane in micrometres.
    pub y_um: f64,
    /// Footprint in square millimetres.
    pub area_mm2: f64,
    /// Local clock architecture.
    pub arch: ClockArch,
    /// Workload clock rate in hertz.
    pub frequency_hz: f64,
    /// Total rail capacitance in farads.
    pub capacitance_f: f64,
    /// Additional irreversible data transitions per rail cycle, from zero to one.
    pub activity: f64,
    /// Additional temperature-independent workload in watts.
    pub fixed_w: f64,
    /// Leakage at the reference temperature in watts.
    pub leak_ref_w: f64,
    /// Optional local signoff limit, degrees Celsius.
    pub t_max_c: Option<f64>,
}

/// Physical channel between two islands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkKind {
    /// Synchronous distributed RC line.
    SyncWire,
    /// Adjacent-tier copper interconnect.
    HybridBond,
    /// Serialized electrical data.
    SerDes,
    /// Wavelength-division multiplexed optical path.
    OpticalWdm,
}

impl LinkKind {
    /// Edition 2028 spelling.
    pub fn key(self) -> &'static str {
        match self {
            Self::SyncWire => "wire",
            Self::HybridBond => "hybrid_bond",
            Self::SerDes => "serdes",
            Self::OpticalWdm => "wdm",
        }
    }
}

/// Directed data flow. Bond heat flows in both directions.
#[derive(Clone, Debug, PartialEq)]
pub struct SpatialLinkChannel {
    /// Stable channel identifier.
    pub id: u32,
    /// Unique nonempty channel name.
    pub name: String,
    /// Source island identifier.
    pub src: u32,
    /// Destination island identifier.
    pub dst: u32,
    /// Transport medium.
    pub kind: LinkKind,
    /// Routed length in micrometres.
    pub length_um: f64,
    /// Parallel data lanes or optical carriers.
    pub lanes: u32,
    /// Payload bits in each word.
    pub word_bits: u32,
    /// Aggregate words per second across all lanes.
    pub words_per_sec: f64,
    /// WDM path bends.
    pub bends: u32,
    /// WDM waveguide crossings.
    pub crossings: u32,
    /// Parallel through-silicon vias across the bond.
    pub tsvs: u32,
    /// Parallel copper pads across the bond.
    pub cu_bumps: u32,
}

impl SpatialLinkChannel {
    /// Aggregate payload throughput in bits per second.
    pub fn bit_rate(&self) -> f64 {
        self.words_per_sec * f64::from(self.word_bits)
    }

    /// Parallel copper paths. [I] UNCALIBRATED kA/L with k = 400 W/(m K),
    /// 25 µm² cross section, 50 µm via depth and 10 µm pad height.
    /// The routed channel length also includes electrical fanout.
    pub fn bond_conductance_w_per_k(&self) -> f64 {
        f64::from(self.tsvs) * 0.0002 + f64::from(self.cu_bumps) * 0.001
    }
}

/// [I] UNCALIBRATED shared process, cooling and signoff parameters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpatialConfig {
    /// Sink boundary temperature in degrees Celsius.
    pub ambient_c: f64,
    /// Leakage, copper and ring trim reference in degrees Celsius.
    pub t_ref_c: f64,
    /// Temperature rise that doubles leakage in kelvin.
    pub doubling_k: f64,
    /// Sink resistance times footprint, K mm²/W.
    pub sink_k_mm2_per_w: f64,
    /// Oxide resistance times overlapping area, K mm²/W.
    pub oxide_k_mm2_per_w: f64,
    /// Lateral resistance per millimetre between centres, K/(W mm).
    pub lateral_k_per_w_mm: f64,
    /// Thermal capacitance per unit footprint, J/(K mm²).
    pub heat_capacity_j_per_k_mm2: f64,
    /// Supply swing, volts.
    pub vdd_v: f64,
    /// Electrical to optical or optical to electrical interface energy, J/bit.
    pub conversion_j_per_bit: f64,
    /// Minimum loaded clock Q.
    pub min_q: f64,
    /// Maximum allowed synchronous phase error in degrees.
    pub max_skew_deg: f64,
    /// Required SerDes SNR for the target BER in dB.
    pub min_snr_db: f64,
    /// Absolute junction cutoff in degrees Celsius.
    pub t_runaway_c: f64,
    /// Strict fixed-point residual tolerance in kelvin.
    pub tol_k: f64,
    /// Maximum nonlinear evaluations per solve.
    pub max_iters: usize,
}

impl Default for SpatialConfig {
    fn default() -> Self {
        Self {
            ambient_c: 25.0,
            t_ref_c: 25.0,
            doubling_k: 22.0,
            sink_k_mm2_per_w: 12.0,
            oxide_k_mm2_per_w: 20.0,
            lateral_k_per_w_mm: 50.0,
            heat_capacity_j_per_k_mm2: 0.0002,
            vdd_v: 0.8,
            conversion_j_per_bit: 0.5e-12,
            min_q: 5.0,
            max_skew_deg: 20.0,
            min_snr_db: 17.0,
            t_runaway_c: crate::co_sim_3d::T_MAX_K - 273.15,
            tol_k: 1e-12,
            max_iters: crate::co_sim_3d::MAX_THERMAL_ITERS,
        }
    }
}

impl SpatialConfig {
    pub(crate) const COPPER_PER_K: f64 = 0.00393;

    /// Linear copper resistivity relative to the trim point.
    pub(crate) fn copper(&self, t_c: f64) -> f64 {
        1.0 + Self::COPPER_PER_K * (t_c - self.t_ref_c)
    }
}

/// Ordered islands and channels. IDs can be sparse.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SpatialSimTopology {
    /// Rows of the thermal network.
    pub islands: Vec<IslandNode>,
    /// Directed channels, in report order.
    pub links: Vec<SpatialLinkChannel>,
    /// Shared parameters.
    pub config: SpatialConfig,
}

pub(crate) fn positive(x: f64) -> bool {
    x.is_normal() && x > 0.0
}

pub(crate) fn temperature(t: f64) -> bool {
    t.is_finite() && t > -273.15
}

impl SpatialSimTopology {
    /// Validate physical inputs, endpoint references and grounded thermal connectivity.
    pub fn validate(&self) -> Result<(), &'static str> {
        super::thermal::ThermalNetwork::new(self).map(|_| ())
    }

    pub(super) fn indices(&self) -> Result<BTreeMap<u32, usize>, &'static str> {
        let c = self.config;
        if self.islands.is_empty()
            || ![c.ambient_c, c.t_ref_c, c.t_runaway_c]
                .into_iter()
                .all(temperature)
            || ![
                c.copper(c.ambient_c),
                c.doubling_k,
                c.sink_k_mm2_per_w,
                c.oxide_k_mm2_per_w,
                c.lateral_k_per_w_mm,
                c.heat_capacity_j_per_k_mm2,
                c.vdd_v,
                c.conversion_j_per_bit,
                c.min_q,
                c.max_skew_deg,
                c.min_snr_db,
                c.tol_k,
            ]
            .into_iter()
            .all(positive)
            || c.max_iters == 0
            || c.max_skew_deg > 360.0
        {
            return Err("invalid spatial topology or process parameters");
        }
        let mut index = BTreeMap::new();
        let mut names = BTreeSet::new();
        for (i, node) in self.islands.iter().enumerate() {
            if index.insert(node.id, i).is_some()
                || node.name.trim().is_empty()
                || !names.insert(node.name.trim())
                || !node.x_um.is_finite()
                || !node.y_um.is_finite()
                || ![
                    node.area_mm2,
                    node.frequency_hz,
                    node.capacitance_f,
                    node.frequency_hz * node.capacitance_f * c.vdd_v.powi(2),
                ]
                .into_iter()
                .all(positive)
                || !(0.0..=1.0).contains(&node.activity)
                || !node.fixed_w.is_finite()
                || node.fixed_w < 0.0
                || !node.leak_ref_w.is_finite()
                || node.leak_ref_w < 0.0
                || node.t_max_c.is_some_and(|t| !temperature(t))
            {
                return Err("invalid or duplicate island");
            }
        }

        let mut ids = BTreeSet::new();
        names.clear();
        for link in &self.links {
            let src = *index.get(&link.src).ok_or("unknown link source")?;
            let dst = *index.get(&link.dst).ok_or("unknown link destination")?;
            let bond = link.kind == LinkKind::HybridBond;
            if !ids.insert(link.id)
                || link.name.trim().is_empty()
                || !names.insert(link.name.trim())
                || src == dst
                || !positive(link.length_um)
                || !positive(link.words_per_sec)
                || link.lanes == 0
                || !positive(link.bit_rate())
                || bond != (link.tsvs != 0 || link.cu_bumps != 0)
                || (bond && self.islands[src].tier.abs_diff(self.islands[dst].tier) != 1)
                || (link.kind != LinkKind::OpticalWdm && (link.bends != 0 || link.crossings != 0))
            {
                return Err("invalid or duplicate physical link");
            }
            if link.kind == LinkKind::OpticalWdm {
                super::links::wdm_config(link).validate()?;
            }
        }
        Ok(index)
    }
}
