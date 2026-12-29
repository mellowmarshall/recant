#![doc = "Slow-ramp adiabatic cell characterization tables and physics-grounded LUT evaluation for A-STA."]

use std::collections::BTreeMap;

use crate::asta_char_model::AnalyticalCharacterizer;
use crate::r4lal::R4lalCellKind;

#[doc = "Silicon process corner for multi-corner A-STA signoff."]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ProcessCorner {
    #[doc = "Typical NMOS and PMOS."]
    Tt,
    #[doc = "Slow NMOS and slow PMOS."]
    Ss,
    #[doc = "Fast NMOS and fast PMOS."]
    Ff,
}

impl ProcessCorner {
    #[doc = "All three signoff corners in deterministic order."]
    pub const ALL: [Self; 3] = [Self::Tt, Self::Ss, Self::Ff];

    #[doc = "Canonical uppercase corner token."]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Tt => "TT",
            Self::Ss => "SS",
            Self::Ff => "FF",
        }
    }

    #[doc = "Parse a corner token (`TT`, `SS`, `FF`)."]
    pub fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_uppercase().as_str() {
            "TT" => Ok(Self::Tt),
            "SS" => Ok(Self::Ss),
            "FF" => Ok(Self::Ff),
            other => Err(format!("unknown process corner {other:?}")),
        }
    }
}

#[doc = "4-phase adiabatic clock waveform shape governing `t_ramp_s` and timing-window semantics."]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ClockWaveform {
    #[doc = "4-phase trapezoidal clock (`t_ramp_s` nominally `0.25 / f_clk`)."]
    Trapezoid,
    #[doc = "4-phase pure sinusoidal clock (`t_ramp_s` nominally `0.50 / f_clk`)."]
    Sine,
}

impl ClockWaveform {
    #[doc = "Canonical lowercase waveform token."]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Trapezoid => "trapezoid",
            Self::Sine => "sine",
        }
    }

    #[doc = "Parse a waveform identifier (`trapezoid` or `sine`)."]
    pub fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "trapezoid" | "trapezoidal" => Ok(Self::Trapezoid),
            "sine" | "sinusoidal" => Ok(Self::Sine),
            other => Err(format!("unsupported clock waveform {other:?}")),
        }
    }

    #[doc = "Validate that `t_ramp_s` matches this waveform's fraction of `1 / freq_hz`."]
    pub fn validate_ramp(self, freq_hz: f64, t_ramp_s: f64) -> Result<(), String> {
        if !freq_hz.is_finite() || freq_hz <= 0.0 || !t_ramp_s.is_finite() || t_ramp_s <= 0.0 {
            return Err("freq_hz and t_ramp_s must be finite and > 0".into());
        }
        let ratio = t_ramp_s * freq_hz;
        let ok = match self {
            Self::Trapezoid => (0.10..=0.35).contains(&ratio),
            Self::Sine => (0.40..=0.55).contains(&ratio),
        };
        if !ok {
            return Err(format!(
                "t_ramp_s * f_clk ({ratio:.4}) incompatible with {} waveform",
                self.as_str()
            ));
        }
        Ok(())
    }
}

#[doc = "Supported semiconductor technology nodes for cross-node A-STA evaluation."]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TechNode {
    #[doc = "GlobalFoundries GF180MCU 180 nm 5LM 9K 3.3V planar node."]
    Gf180Mcu5Lm9k,
    #[doc = "GlobalFoundries 22FDX 22 nm FD-SOI low-leakage target."]
    Gf22Fdx,
    #[doc = "ASAP7 7 nm FinFET predictive BSIM-CMG node."]
    Asap7,
}

impl TechNode {
    #[doc = "Canonical short node identifier."]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Gf180Mcu5Lm9k => "gf180mcu_5lm_9k",
            Self::Gf22Fdx => "gf22fdx",
            Self::Asap7 => "asap7_7nm",
        }
    }

    #[doc = "Honest provenance label for built-in analytical estimates (never claimed as `[S]`)."]
    pub const fn analytical_provenance(self) -> &'static str {
        match self {
            Self::Gf180Mcu5Lm9k => "[I] ANALYTICAL_ESTIMATE_GF180MCU",
            Self::Gf22Fdx => "[I] ANALYTICAL_ESTIMATE_22FDX",
            Self::Asap7 => "[I] ANALYTICAL_ESTIMATE_ASAP7",
        }
    }

    #[doc = "Effective MOSFET threshold voltage Vth used for overdrive and non-adiabatic floor physics."]
    pub const fn vth_eff_v(self) -> f64 {
        match self {
            Self::Gf180Mcu5Lm9k => 0.70,
            Self::Gf22Fdx => 0.35,
            Self::Asap7 => 0.30,
        }
    }

    #[doc = "Minimum permissible operating Vdd strictly above the sub-threshold cliff."]
    pub const fn vdd_min_v(self) -> f64 {
        match self {
            Self::Gf180Mcu5Lm9k => 0.85,
            Self::Gf22Fdx => 0.50,
            Self::Asap7 => 0.45,
        }
    }

    #[doc = "Maximum permissible operating Vdd for reliable gate oxide lifetime."]
    pub const fn vdd_max_v(self) -> f64 {
        match self {
            Self::Gf180Mcu5Lm9k => 3.60,
            Self::Gf22Fdx => 1.00,
            Self::Asap7 => 0.90,
        }
    }

    #[doc = "Validate that `vdd_v` is finite and strictly inside the node's supra-threshold envelope."]
    pub fn validate_vdd(self, vdd_v: f64) -> Result<(), String> {
        if !vdd_v.is_finite() || vdd_v < self.vdd_min_v() || vdd_v > self.vdd_max_v() {
            return Err(format!(
                "Vdd {vdd_v} V outside valid supra-threshold range [{:.2}, {:.2}] V for {} (Vth={:.2} V)",
                self.vdd_min_v(),
                self.vdd_max_v(),
                self.as_str(),
                self.vth_eff_v()
            ));
        }
        Ok(())
    }

    #[doc = "Nominal operating supply voltage in volts."]
    pub const fn nominal_vdd_v(self) -> f64 {
        match self {
            Self::Gf180Mcu5Lm9k => 1.9,
            Self::Gf22Fdx => 0.80,
            Self::Asap7 => 0.70,
        }
    }

    #[doc = "Nominal operating clock frequency in Hz."]
    pub const fn nominal_freq_hz(self) -> f64 {
        match self {
            Self::Gf180Mcu5Lm9k => 1.0e6,
            Self::Gf22Fdx => 50.0e6,
            Self::Asap7 => 1.0e9,
        }
    }
}

#[doc = "One slow-ramp characterization operating point for a cell and corner."]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SlowRampSample {
    #[doc = "Supply voltage Vdd in volts."]
    pub vdd_v: f64,
    #[doc = "Junction temperature in degrees Celsius."]
    pub temp_c: f64,
    #[doc = "Characterization ramp duration T_ramp in seconds."]
    pub t_ramp_s: f64,
    #[doc = "Effective pass-network on-resistance R_on in ohms."]
    pub r_on_ohm: f64,
    #[doc = "Effective intrinsic capacitance for logical-0 pattern in farads."]
    pub c_eff_data0_f: f64,
    #[doc = "Effective intrinsic capacitance for logical-1 pattern in farads."]
    pub c_eff_data1_f: f64,
    #[doc = "Static cell leakage power in watts."]
    pub leakage_w: f64,
    #[doc = "Intrinsic adiabatic ramp dissipation per cycle at `t_ramp_s` in joules."]
    pub e_adiab_j: f64,
    #[doc = "Ramp-slope-independent non-adiabatic switching floor (`C * Vth^2`) in joules."]
    pub e_nonadiab_j: f64,
}

impl SlowRampSample {
    #[doc = "Validate finite positive physical bounds against `node`."]
    pub fn validate(&self, node: TechNode) -> Result<(), String> {
        node.validate_vdd(self.vdd_v)?;
        for (k, v) in [
            ("t_ramp_s", self.t_ramp_s),
            ("r_on_ohm", self.r_on_ohm),
            ("c_eff_data0_f", self.c_eff_data0_f),
            ("c_eff_data1_f", self.c_eff_data1_f),
        ] {
            if !v.is_finite() || v <= 0.0 {
                return Err(format!("invalid characterization {k}={v}"));
            }
        }
        if !self.temp_c.is_finite() || !(-55.0..=175.0).contains(&self.temp_c) {
            return Err(format!("invalid characterization temp_c={}", self.temp_c));
        }
        for (k, v) in [
            ("leakage_w", self.leakage_w),
            ("e_adiab_j", self.e_adiab_j),
            ("e_nonadiab_j", self.e_nonadiab_j),
        ] {
            if !v.is_finite() || v < 0.0 {
                return Err(format!("invalid characterization {k}={v}"));
            }
        }
        Ok(())
    }
}

#[doc = "Interpolated slow-ramp cell evaluation result at a concrete operating point."]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CellEval {
    #[doc = "Interpolated channel on-resistance R_on in ohms."]
    pub r_on_ohm: f64,
    #[doc = "Interpolated intrinsic cell capacitance C_eff in farads."]
    pub c_eff_f: f64,
    #[doc = "Total node capacitance `(C_eff + C_load)` in farads."]
    pub c_node_f: f64,
    #[doc = "RC time constant `(R_on + R_wire) * C_node` in seconds."]
    pub tau_node_s: f64,
    #[doc = "Static leakage power in watts."]
    pub leakage_w: f64,
    #[doc = "Intrinsic adiabatic + non-adiabatic energy per cycle in joules (without external load)."]
    pub e_intrinsic_j: f64,
    #[doc = "Incremental external wire and load adiabatic ramp loss per cycle in joules."]
    pub e_load_j: f64,
    #[doc = "Total dynamic energy per cycle `(e_intrinsic_j + e_load_j)` in joules."]
    pub e_dynamic_j: f64,
    #[doc = "Static leakage energy over one full clock period `1 / f_clk` in joules."]
    pub e_leak_j: f64,
    #[doc = "Total energy per cycle `(e_dynamic_j + e_leak_j)` in joules."]
    pub e_total_j: f64,
    #[doc = "Cell internal setup requirement in seconds."]
    pub t_setup_s: f64,
    #[doc = "Cell internal hold requirement in seconds."]
    pub t_hold_s: f64,
}

#[doc = "Slow-ramp LUT table for one `(R4lalCellKind, ProcessCorner)` pair."]
#[derive(Clone, Debug, PartialEq)]
pub struct CellCharTable {
    #[doc = "Semiconductor technology node."]
    pub node: TechNode,
    #[doc = "Cell primitive kind."]
    pub kind: R4lalCellKind,
    #[doc = "Process corner."]
    pub corner: ProcessCorner,
    #[doc = "Intrinsic setup time requirement in seconds."]
    pub t_setup_s: f64,
    #[doc = "Intrinsic hold time requirement in seconds."]
    pub t_hold_s: f64,
    #[doc = "Characterized slow-ramp LUT points spanning `(V, T, T_ramp)`."]
    pub samples: Vec<SlowRampSample>,
}

impl CellCharTable {
    #[doc = "Validate that the table has at least one physically valid sample."]
    pub fn validate(&self) -> Result<(), String> {
        if self.samples.is_empty() {
            return Err(format!(
                "empty char table for {} ({})",
                self.kind.cell_name(),
                self.corner.as_str()
            ));
        }
        if !self.t_setup_s.is_finite()
            || self.t_setup_s < 0.0
            || !self.t_hold_s.is_finite()
            || self.t_hold_s < 0.0
        {
            return Err("invalid cell setup/hold constraint".into());
        }
        for s in &self.samples {
            s.validate(self.node)?;
        }
        Ok(())
    }

    #[doc = "Interpolate `R_on(V,T)`, `C_eff(V,bit)`, leakage over `period_s`, and non-double-counted energy."]
    #[allow(clippy::too_many_arguments)]
    pub fn evaluate(
        &self,
        vdd_v: f64,
        temp_c: f64,
        t_ramp_s: f64,
        period_s: f64,
        c_load_f: f64,
        r_wire_ohm: f64,
        data_bit: bool,
    ) -> Result<CellEval, String> {
        self.node.validate_vdd(vdd_v)?;
        if !self.t_setup_s.is_finite()
            || self.t_setup_s < 0.0
            || !self.t_hold_s.is_finite()
            || self.t_hold_s < 0.0
        {
            return Err("invalid cell setup/hold constraint".into());
        }
        if !temp_c.is_finite()
            || !(-55.0..=175.0).contains(&temp_c)
            || !t_ramp_s.is_finite()
            || t_ramp_s <= 0.0
            || !period_s.is_finite()
            || period_s <= 0.0
            || period_s * 1.000_001 < 2.0 * t_ramp_s
            || !c_load_f.is_finite()
            || c_load_f < 0.0
            || !r_wire_ohm.is_finite()
            || r_wire_ohm < 0.0
        {
            return Err("invalid operating point for cell characterization".into());
        }

        let vth = self.node.vth_eff_v();
        let mut w_vt_sum = 0.0;
        let mut w_vtr_sum = 0.0;
        let mut r_on = 0.0;
        let mut c_eff = 0.0;
        let mut leak_lin = 0.0;
        let mut e_adiab = 0.0;
        let mut e_nonadiab = 0.0;

        for s in &self.samples {
            let dv = (vdd_v - s.vdd_v) / s.vdd_v;
            let dt = (temp_c - s.temp_c) / 40.0;
            let dr = (t_ramp_s / s.t_ramp_s).ln();
            let w_vt = 1.0 / (dv * dv + dt * dt + 1e-6);
            let w_vtr = 1.0 / (dv * dv + dt * dt + 0.25 * dr * dr + 1e-6);
            let c_pat = if data_bit {
                s.c_eff_data1_f
            } else {
                s.c_eff_data0_f
            };
            let v_ratio = (s.vdd_v - vth) / (vdd_v - vth);
            let t_scale = (1.0 + 0.0025 * (temp_c - s.temp_c)).max(0.5);
            let r_adj = s.r_on_ohm * v_ratio * t_scale;
            let leak_adj = s.leakage_w * ((temp_c - s.temp_c) / 35.0).exp();
            let e_adiab_adj = s.e_adiab_j * (s.t_ramp_s / t_ramp_s) * (vdd_v / s.vdd_v).powi(2);

            w_vt_sum += w_vt;
            w_vtr_sum += w_vtr;
            r_on += w_vt * r_adj;
            c_eff += w_vt * c_pat;
            leak_lin += w_vt * leak_adj;
            e_nonadiab += w_vt * s.e_nonadiab_j;
            e_adiab += w_vtr * e_adiab_adj;
        }
        r_on /= w_vt_sum;
        c_eff /= w_vt_sum;
        let leakage_w = leak_lin / w_vt_sum;
        e_nonadiab /= w_vt_sum;
        e_adiab /= w_vtr_sum;

        let c_node_f = c_eff + c_load_f;
        let r_eff = r_on + r_wire_ohm;
        let tau_node_s = r_eff * c_node_f;
        let e_intrinsic_j = e_adiab + e_nonadiab;
        let e_load_j = 2.0
            * (r_on * (2.0 * c_eff * c_load_f + c_load_f * c_load_f)
                + r_wire_ohm * c_node_f * c_node_f)
            * vdd_v
            * vdd_v
            / t_ramp_s;
        let e_dynamic_j = e_intrinsic_j + e_load_j;
        let e_leak_j = leakage_w * period_s;

        Ok(CellEval {
            r_on_ohm: r_on,
            c_eff_f: c_eff,
            c_node_f,
            tau_node_s,
            leakage_w,
            e_intrinsic_j,
            e_load_j,
            e_dynamic_j,
            e_leak_j,
            e_total_j: e_dynamic_j + e_leak_j,
            t_setup_s: self.t_setup_s,
            t_hold_s: self.t_hold_s,
        })
    }
}

#[doc = "Trait for pluggable slow-ramp adiabatic cell characterizers (SPICE, PSS/LUT, or analytical)."]
pub trait AdiabaticCharacterizer {
    #[doc = "Characterize a cell across slow-ramp `(V, T, T_ramp)` sweeps at `corner`."]
    fn characterize(
        &self,
        node: TechNode,
        kind: R4lalCellKind,
        corner: ProcessCorner,
    ) -> Result<CellCharTable, String>;
}

#[doc = "Collection of validated slow-ramp characterization tables for one process node."]
#[derive(Clone, Debug, PartialEq)]
pub struct AdiabaticCharLib {
    #[doc = "Target semiconductor technology node."]
    pub node: TechNode,
    #[doc = "Clock waveform under which the characterization tables were extracted."]
    pub waveform: ClockWaveform,
    #[doc = "Honest calibration provenance label (`[S]` only for measured Engine 1 / SPICE files)."]
    pub provenance: String,
    #[doc = "Indexed tables keyed by `(cell_kind, corner)`."]
    pub tables: BTreeMap<(R4lalCellKind, ProcessCorner), CellCharTable>,
}

impl AdiabaticCharLib {
    #[doc = "Build a complete analytical library over all R4LAL-2W cells and `TT/SS/FF` corners."]
    pub fn build(node: TechNode, char_impl: &dyn AdiabaticCharacterizer) -> Result<Self, String> {
        let mut tables = BTreeMap::new();
        for kind in R4lalCellKind::ALL {
            for corner in ProcessCorner::ALL {
                let table = char_impl.characterize(node, kind, corner)?;
                table.validate()?;
                tables.insert((kind, corner), table);
            }
        }
        Ok(Self {
            node,
            waveform: ClockWaveform::Trapezoid,
            provenance: node.analytical_provenance().to_string(),
            tables,
        })
    }

    #[doc = "Validate every table and sample in this library fail-closed."]
    pub fn validate(&self) -> Result<(), String> {
        if self.tables.is_empty() {
            return Err("characterization library is empty".into());
        }
        for ((kind, corner), tbl) in &self.tables {
            if tbl.node != self.node || tbl.kind != *kind || tbl.corner != *corner {
                return Err("characterization table key mismatch".into());
            }
            tbl.validate()?;
        }
        Ok(())
    }

    #[doc = "Built-in GF180MCU `5LM 9K` analytical R4LAL-2W characterization estimate (`[I]`)."]
    pub fn gf180_r4lal_2w() -> Self {
        Self::build(TechNode::Gf180Mcu5Lm9k, &AnalyticalCharacterizer)
            .expect("built-in GF180 analytical char lib is valid")
    }

    #[doc = "Built-in 22FDX analytical R4LAL-2W characterization estimate (`[I]`)."]
    pub fn fdx22_r4lal_2w() -> Self {
        Self::build(TechNode::Gf22Fdx, &AnalyticalCharacterizer)
            .expect("built-in 22FDX analytical char lib is valid")
    }

    #[doc = "Built-in ASAP7 7 nm analytical R4LAL-2W characterization estimate (`[I]`)."]
    pub fn asap7_r4lal_2w() -> Self {
        Self::build(TechNode::Asap7, &AnalyticalCharacterizer)
            .expect("built-in ASAP7 analytical char lib is valid")
    }

    #[doc = "Look up a characterization table by cell kind and process corner."]
    pub fn table(
        &self,
        kind: R4lalCellKind,
        corner: ProcessCorner,
    ) -> Result<&CellCharTable, String> {
        self.tables.get(&(kind, corner)).ok_or_else(|| {
            format!(
                "missing char table for {} ({}) on {}",
                kind.cell_name(),
                corner.as_str(),
                self.node.as_str()
            )
        })
    }
}
