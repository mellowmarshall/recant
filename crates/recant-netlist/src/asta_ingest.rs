#![doc = "Fail-closed cross-engine JSON ingestion for Engine 1 (`recant.asta_char.v1`) and Engine 2 (`recant.em3d_resonator.v1`)."]

use std::collections::{BTreeMap, BTreeSet};

use crate::asta_char::{
    AdiabaticCharLib, CellCharTable, ClockWaveform, ProcessCorner, SlowRampSample, TechNode,
};
use crate::asta_json::{JsonVal, opt_num, opt_str, parse_json_object, req_num, req_str};
use crate::r4lal::R4lalCellKind;

pub use crate::asta_resonator::{
    ENGINE2_RESONATOR_SCHEMA, Em3dResonatorEntry, Em3dResonatorPayload, MAX_RESONATOR_Q,
    parse_em3d_resonator_json, validate_resonator_entry,
};

#[doc = "Schema identifier for Engine 1 slow-ramp adiabatic cell characterization payloads."]
pub const ENGINE1_CHAR_SCHEMA: &str = "recant.asta_char.v1";

const MAX_PHASE_ERR_DEG: f64 = 5.0;

#[doc = "Energy accounting basis declared by an Engine 1 characterization payload (`scope`)."]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Engine1Scope {
    #[doc = "Energy entries already represent one complete logical cell operation."]
    FullCell,
    #[doc = "Energy entries represent mean dissipation per single phase stage; multi-stage cells scale by stage span."]
    PerPhaseStage,
}

impl Engine1Scope {
    #[doc = "Canonical scope token for reporting."]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::FullCell => "full_cell",
            Self::PerPhaseStage => "per_phase_stage",
        }
    }

    #[doc = "Energy multiplier converting a single Engine 1 entry to one complete logical cell operation."]
    pub const fn energy_scale(self, kind: R4lalCellKind) -> f64 {
        match self {
            Self::FullCell => 1.0,
            Self::PerPhaseStage => match kind {
                R4lalCellKind::Fredkin | R4lalCellKind::Cnot => 2.0,
                R4lalCellKind::CuccaroMaj => 4.0,
                R4lalCellKind::Buf
                | R4lalCellKind::Inv
                | R4lalCellKind::Swap
                | R4lalCellKind::Toffoli => 1.0,
            },
        }
    }

    fn parse(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "full_cell" | "per_cell" | "per_op" => Ok(Self::FullCell),
            "per_phase_stage"
            | "single_stage"
            | "mean per phase stage per cycle, four stages per fredkin tile" => {
                Ok(Self::PerPhaseStage)
            }
            _ => Err(format!("unsupported Engine 1 scope {s:?}")),
        }
    }
}

#[doc = "Single characterized cell or macro entry from Engine 1 (`recant.asta_char.v1`)."]
#[derive(Clone, Debug, PartialEq)]
pub struct Engine1CharEntry {
    #[doc = "Cell, device, or macro identifier."]
    pub name: String,
    #[doc = "Effective on-resistance in ohms."]
    pub r_on_ohm: f64,
    #[doc = "Effective switched capacitance in farads."]
    pub c_eff_f: f64,
    #[doc = "Data-0 capacitance in farads (defaults to exact `c_eff_f` when absent)."]
    pub c_eff_data0_f: f64,
    #[doc = "Data-1 capacitance in farads (defaults to exact `c_eff_f` when absent)."]
    pub c_eff_data1_f: f64,
    #[doc = "Adiabatic ramp dissipation energy per cycle in joules (in declared `scope` basis)."]
    pub e_adiab_j: f64,
    #[doc = "Static leakage energy per cycle in joules (in declared `scope` basis)."]
    pub e_leak_j: f64,
    #[doc = "Ramp-slope-independent non-adiabatic energy floor in joules (in declared `scope` basis)."]
    pub e_nonadiab_j: f64,
    #[doc = "Settled quadrature phase error in degrees (explicitly required, `|err| <= 5.0`)."]
    pub phase_err_deg: f64,
    #[doc = "Relative error vs SPICE reference in percent (explicitly required, `0..=10`)."]
    pub spice_ref_err_pct: f64,
    #[doc = "Energy ledger conservation residual in percent (explicitly required, `0..=5`)."]
    pub ledger_residual_pct: f64,
}

#[doc = "Top-level Engine 1 cell characterization payload (`recant.asta_char.v1`)."]
#[derive(Clone, Debug, PartialEq)]
pub struct Engine1CharPayload {
    #[doc = "Schema version token (`recant.asta_char.v1`)."]
    pub schema_version: String,
    #[doc = "Target PDK slug (validated against known nodes)."]
    pub pdk: String,
    #[doc = "Validated technology node."]
    pub node: TechNode,
    #[doc = "Process corner (`TT`, `SS`, `FF`)."]
    pub corner: ProcessCorner,
    #[doc = "Validated 4-phase clock waveform (`trapezoid` or `sine`)."]
    pub waveform: ClockWaveform,
    #[doc = "Validated energy accounting scope (`full_cell` vs `per_phase_stage`)."]
    pub scope: Engine1Scope,
    #[doc = "Characterization junction temperature in degrees Celsius."]
    pub temp_c: f64,
    #[doc = "Supply voltage Vdd in volts."]
    pub vdd_v: f64,
    #[doc = "Operating clock frequency in Hz."]
    pub f_clk_hz: f64,
    #[doc = "Adiabatic ramp duration in seconds."]
    pub t_ramp_s: f64,
    #[doc = "Characterized cell and device entries."]
    pub cells: Vec<Engine1CharEntry>,
}

fn parse_pdk_node_strict(pdk: &str) -> Result<TechNode, String> {
    match pdk.trim().to_ascii_lowercase().as_str() {
        "gf180" | "gf180mcu" | "gf180mcud" | "gf180mcu_5lm_9k" => Ok(TechNode::Gf180Mcu5Lm9k),
        "22fdx" | "gf22fdx" | "gf22" => Ok(TechNode::Gf22Fdx),
        "asap7" | "asap7_7nm" => Ok(TechNode::Asap7),
        other => Err(format!("unknown or unsupported PDK {other:?}")),
    }
}

#[doc = "Map an Engine 1 cell name onto its canonical `R4lalCellKind`."]
pub fn map_engine1_cell_kind(name: &str) -> Option<R4lalCellKind> {
    match name.trim().to_ascii_lowercase().as_str() {
        "r4lal2w_buf" | "buf" | "buffer" => Some(R4lalCellKind::Buf),
        "r4lal2w_inv" | "inv" | "inverter" => Some(R4lalCellKind::Inv),
        "r4lal2w_swap" | "swap" => Some(R4lalCellKind::Swap),
        "r4lal2w_cnot" | "cnot" | "xor" | "xor2" | "xor2_cnot" | "r4lal2w_xor_xnor" => {
            Some(R4lalCellKind::Cnot)
        }
        "r4lal2w_toffoli" | "toffoli" | "ccnot" => Some(R4lalCellKind::Toffoli),
        "r4lal2w_fredkin" | "fredkin" | "q2" | "q2_fredkin" => Some(R4lalCellKind::Fredkin),
        "r4lal2w_cuccaro_maj" | "maj" | "cuccaro_maj" => Some(R4lalCellKind::CuccaroMaj),
        _ => None,
    }
}

fn infer_or_parse_waveform(
    raw_waveform: Option<&str>,
    f_clk_hz: f64,
    t_ramp_s: f64,
) -> Result<ClockWaveform, String> {
    let wf = match raw_waveform {
        Some(w) => ClockWaveform::parse(w)?,
        None => {
            let ratio = t_ramp_s * f_clk_hz;
            if (0.10..=0.35).contains(&ratio) {
                ClockWaveform::Trapezoid
            } else if (0.45..=0.55).contains(&ratio) {
                ClockWaveform::Sine
            } else {
                return Err(format!(
                    "missing waveform and ambiguous t_ramp_s * f_clk ({ratio:.4})"
                ));
            }
        }
    };
    wf.validate_ramp(f_clk_hz, t_ramp_s)?;
    Ok(wf)
}

#[doc = "Validate a public `Engine1CharPayload` struct with the exact same fail-closed physics and quality rules as JSON ingestion."]
pub fn validate_engine1_payload(p: &Engine1CharPayload) -> Result<(), String> {
    if p.schema_version != ENGINE1_CHAR_SCHEMA {
        return Err(format!(
            "unsupported Engine 1 schema {:?}, expected {ENGINE1_CHAR_SCHEMA:?}",
            p.schema_version
        ));
    }
    let parsed_node = parse_pdk_node_strict(&p.pdk)?;
    if parsed_node != p.node {
        return Err(format!(
            "Engine 1 pdk {:?} ({}) disagrees with node {}",
            p.pdk,
            parsed_node.as_str(),
            p.node.as_str()
        ));
    }
    if !p.temp_c.is_finite() || !(-55.0..=175.0).contains(&p.temp_c) {
        return Err(format!(
            "Engine 1 temp_c {} out of range -55..=175",
            p.temp_c
        ));
    }
    p.node.validate_vdd(p.vdd_v)?;
    p.waveform.validate_ramp(p.f_clk_hz, p.t_ramp_s)?;
    if p.cells.is_empty() {
        return Err("Engine 1 payload contains no characterized cells or devices".into());
    }
    for entry in &p.cells {
        if !entry.r_on_ohm.is_finite()
            || entry.r_on_ohm <= 0.0
            || !entry.c_eff_f.is_finite()
            || entry.c_eff_f <= 0.0
        {
            return Err(format!(
                "Engine 1 entry {:?} requires positive finite r_on_ohm and c_eff_f",
                entry.name
            ));
        }
        if !entry.c_eff_data0_f.is_finite()
            || entry.c_eff_data0_f <= 0.0
            || !entry.c_eff_data1_f.is_finite()
            || entry.c_eff_data1_f <= 0.0
        {
            return Err(format!(
                "Engine 1 entry {:?} invalid c_eff_data0/1",
                entry.name
            ));
        }
        if !entry.e_adiab_j.is_finite()
            || entry.e_adiab_j < 0.0
            || !entry.e_leak_j.is_finite()
            || entry.e_leak_j < 0.0
            || !entry.e_nonadiab_j.is_finite()
            || entry.e_nonadiab_j < 0.0
        {
            return Err(format!(
                "Engine 1 entry {:?} has negative or non-finite energy",
                entry.name
            ));
        }
        if !entry.phase_err_deg.is_finite() || entry.phase_err_deg.abs() > MAX_PHASE_ERR_DEG {
            return Err(format!(
                "Engine 1 entry {:?} |phase_err_deg| {:.3} exceeds {MAX_PHASE_ERR_DEG} deg",
                entry.name,
                entry.phase_err_deg.abs()
            ));
        }
        if !entry.spice_ref_err_pct.is_finite() || !(0.0..=10.0).contains(&entry.spice_ref_err_pct)
        {
            return Err(format!(
                "Engine 1 entry {:?} spice_ref_err_pct {} out of 0..=10%",
                entry.name, entry.spice_ref_err_pct
            ));
        }
        if !entry.ledger_residual_pct.is_finite()
            || !(0.0..=5.0).contains(&entry.ledger_residual_pct)
        {
            return Err(format!(
                "Engine 1 entry {:?} ledger_residual_pct {} out of 0..=5%",
                entry.name, entry.ledger_residual_pct
            ));
        }
    }
    Ok(())
}

#[doc = "Parse Engine 1 Interface A JSON (`schema_version: \"recant.asta_char.v1\"`) fail-closed."]
pub fn parse_engine1_char_json(json: &str) -> Result<Engine1CharPayload, String> {
    let obj = parse_json_object(json)?;
    let schema = req_str(&obj, "schema_version")?.to_string();
    let pdk = req_str(&obj, "pdk")?.to_string();
    let node = parse_pdk_node_strict(&pdk)?;
    let corner = ProcessCorner::parse(req_str(&obj, "corner")?)?;
    let temp_c = req_num(&obj, "temp_c")?;
    let vdd_v = req_num(&obj, "vdd_v")?;
    let f_clk_hz = req_num(&obj, "f_clk_hz")?;
    let t_ramp_s = req_num(&obj, "t_ramp_s")?;
    let waveform = infer_or_parse_waveform(opt_str(&obj, "waveform")?, f_clk_hz, t_ramp_s)?;
    let scope = Engine1Scope::parse(req_str(&obj, "scope")?)?;

    let mut cells = Vec::new();
    for key in ["cells", "devices"] {
        if let Some(val) = obj.get(key) {
            let JsonVal::Arr(items) = val else {
                return Err(format!("Engine 1 field {key:?} must be an array"));
            };
            for item in items {
                let JsonVal::Obj(m) = item else {
                    return Err(format!("Engine 1 {key} item must be an object"));
                };
                let name = req_str(m, "name")?.to_string();
                let r_on_ohm = req_num(m, "r_on_ohm")?;
                let c_eff_f = req_num(m, "c_eff_f")?;
                let c_eff_data0_f = opt_num(m, "c_eff_data0_f")?.unwrap_or(c_eff_f);
                let c_eff_data1_f = opt_num(m, "c_eff_data1_f")?.unwrap_or(c_eff_f);
                let e_adiab_j = req_num(m, "e_adiab_j")?;
                let e_leak_j = req_num(m, "e_leak_j")?;
                let e_nonadiab_j = req_num(m, "e_nonadiab_j")?;
                let phase_err_deg = req_num(m, "phase_err_deg")?;
                let spice_ref_err_pct = req_num(m, "spice_ref_err_pct")?;
                let ledger_residual_pct = req_num(m, "ledger_residual_pct")?;
                cells.push(Engine1CharEntry {
                    name,
                    r_on_ohm,
                    c_eff_f,
                    c_eff_data0_f,
                    c_eff_data1_f,
                    e_adiab_j,
                    e_leak_j,
                    e_nonadiab_j,
                    phase_err_deg,
                    spice_ref_err_pct,
                    ledger_residual_pct,
                });
            }
        }
    }
    let payload = Engine1CharPayload {
        schema_version: schema,
        pdk,
        node,
        corner,
        waveform,
        scope,
        temp_c,
        vdd_v,
        f_clk_hz,
        t_ramp_s,
        cells,
    };
    validate_engine1_payload(&payload)?;
    Ok(payload)
}

fn default_setup_hold(node: TechNode, kind: R4lalCellKind, corner: ProcessCorner) -> (f64, f64) {
    let base = match node {
        TechNode::Gf180Mcu5Lm9k => 2.0e-9,
        TechNode::Gf22Fdx => 60.0e-12,
        TechNode::Asap7 => 8.0e-12,
    };
    let mult = match corner {
        ProcessCorner::Tt => 1.0,
        ProcessCorner::Ss => 1.38,
        ProcessCorner::Ff => 0.74,
    };
    let depth = match kind {
        R4lalCellKind::Buf | R4lalCellKind::Inv | R4lalCellKind::Swap => 1.0,
        R4lalCellKind::Cnot | R4lalCellKind::Fredkin => 1.25,
        R4lalCellKind::Toffoli | R4lalCellKind::CuccaroMaj => 1.55,
    };
    (base * depth * mult, base * 0.75 * mult)
}

#[doc = "Build a strict `[S] ENGINE1_JSON` library scaling per-phase-stage scopes to full-cell energies."]
pub fn lib_from_engine1_payloads(
    payloads: &[Engine1CharPayload],
) -> Result<AdiabaticCharLib, String> {
    let first = payloads.first().ok_or("no Engine 1 payloads supplied")?;
    let node = first.node;
    let waveform = first.waveform;
    let mut tables: BTreeMap<(R4lalCellKind, ProcessCorner), CellCharTable> = BTreeMap::new();
    let mut seen_pts: BTreeSet<(R4lalCellKind, ProcessCorner, u64, u64, u64)> = BTreeSet::new();

    for p in payloads {
        validate_engine1_payload(p)?;
        if p.node != node {
            return Err("mixed PDK nodes across Engine 1 payloads".into());
        }
        if p.waveform != waveform {
            return Err(format!(
                "mixed clock waveforms ({} vs {}) across Engine 1 payloads",
                waveform.as_str(),
                p.waveform.as_str()
            ));
        }
        let mut seen_in_payload = BTreeSet::new();
        for entry in &p.cells {
            let kind = map_engine1_cell_kind(&entry.name)
                .ok_or_else(|| format!("unknown Engine 1 R4LAL-2W cell name {:?}", entry.name))?;
            if !seen_in_payload.insert(kind) {
                return Err(format!(
                    "duplicate Engine 1 cell kind {} (alias {:?}) in same payload",
                    kind.cell_name(),
                    entry.name
                ));
            }
            let pt_key = (
                kind,
                p.corner,
                p.vdd_v.to_bits(),
                p.temp_c.to_bits(),
                p.t_ramp_s.to_bits(),
            );
            if !seen_pts.insert(pt_key) {
                return Err(format!(
                    "duplicate operating point for {} ({})",
                    kind.cell_name(),
                    p.corner.as_str()
                ));
            }
            let e_scale = p.scope.energy_scale(kind);
            let sample = SlowRampSample {
                vdd_v: p.vdd_v,
                temp_c: p.temp_c,
                t_ramp_s: p.t_ramp_s,
                r_on_ohm: entry.r_on_ohm,
                c_eff_data0_f: entry.c_eff_data0_f,
                c_eff_data1_f: entry.c_eff_data1_f,
                leakage_w: entry.e_leak_j * e_scale * p.f_clk_hz,
                e_adiab_j: entry.e_adiab_j * e_scale,
                e_nonadiab_j: entry.e_nonadiab_j * e_scale,
            };
            sample.validate(node)?;
            let (t_setup_s, t_hold_s) = default_setup_hold(node, kind, p.corner);
            let tbl = tables
                .entry((kind, p.corner))
                .or_insert_with(|| CellCharTable {
                    node,
                    kind,
                    corner: p.corner,
                    t_setup_s,
                    t_hold_s,
                    samples: Vec::new(),
                });
            tbl.samples.push(sample);
        }
    }
    let lib = AdiabaticCharLib {
        node,
        waveform,
        provenance: format!(
            "[S] ENGINE1_JSON ({ENGINE1_CHAR_SCHEMA}, waveform={}, scope={})",
            waveform.as_str(),
            first.scope.as_str()
        ),
        tables,
    };
    lib.validate()?;
    Ok(lib)
}

#[doc = "Parse a single Engine 1 JSON into a strict `[S] ENGINE1_JSON` library (no unmeasured fallback)."]
pub fn lib_from_engine1_json(json: &str) -> Result<(AdiabaticCharLib, Engine1CharPayload), String> {
    let payload = parse_engine1_char_json(json)?;
    let lib = lib_from_engine1_payloads(std::slice::from_ref(&payload))?;
    Ok((lib, payload))
}

#[doc = "Overlay Engine 1 entries onto the analytical library, honestly tagged `[I] HYBRID_ENGINE1_ANALYTICAL`."]
pub fn lib_from_engine1_json_hybrid(
    json: &str,
) -> Result<(AdiabaticCharLib, Engine1CharPayload), String> {
    let payload = parse_engine1_char_json(json)?;
    let measured = lib_from_engine1_payloads(std::slice::from_ref(&payload))?;
    let mut lib = match payload.node {
        TechNode::Gf180Mcu5Lm9k => AdiabaticCharLib::gf180_r4lal_2w(),
        TechNode::Gf22Fdx => AdiabaticCharLib::fdx22_r4lal_2w(),
        TechNode::Asap7 => AdiabaticCharLib::asap7_r4lal_2w(),
    };
    lib.waveform = payload.waveform;
    for (k, tbl) in measured.tables {
        lib.tables.insert(k, tbl);
    }
    lib.provenance = format!(
        "[I] HYBRID_ENGINE1_PLUS_ANALYTICAL_ESTIMATE ({}, corner={}, scope={})",
        payload.schema_version,
        payload.corner.as_str(),
        payload.scope.as_str()
    );
    Ok((lib, payload))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn valid_sine_payload() -> Engine1CharPayload {
        Engine1CharPayload {
            schema_version: ENGINE1_CHAR_SCHEMA.into(),
            pdk: "gf180".into(),
            node: TechNode::Gf180Mcu5Lm9k,
            corner: ProcessCorner::Tt,
            waveform: ClockWaveform::Sine,
            scope: Engine1Scope::FullCell,
            temp_c: 27.0,
            vdd_v: 1.9,
            f_clk_hz: 1.0e6,
            t_ramp_s: 500.0e-9,
            cells: vec![Engine1CharEntry {
                name: "q2_fredkin".into(),
                r_on_ohm: 32_478.6,
                c_eff_f: 6.9553e-14,
                c_eff_data0_f: 6.9553e-14,
                c_eff_data1_f: 6.9553e-14,
                e_adiab_j: 2.0893e-16,
                e_leak_j: 4.5986e-17,
                e_nonadiab_j: 1.2530e-14,
                phase_err_deg: 0.02,
                spice_ref_err_pct: 0.2,
                ledger_residual_pct: 0.1,
            }],
        }
    }

    #[test]
    fn rust_struct_builder_enforces_phase_err_sine_ramp_and_exact_scope() {
        assert!(lib_from_engine1_payloads(&[valid_sine_payload()]).is_ok());

        for bad_phase in [180.0, -9999.0, f64::NAN] {
            let mut p = valid_sine_payload();
            p.cells[0].phase_err_deg = bad_phase;
            assert!(lib_from_engine1_payloads(&[p]).is_err());
        }

        let mut bad_ramp = valid_sine_payload();
        bad_ramp.t_ramp_s = 250.0e-9;
        assert!(lib_from_engine1_payloads(&[bad_ramp]).is_err());

        let base_json = r#"{"schema_version":"recant.asta_char.v1","pdk":"gf180","corner":"TT","temp_c":27,"vdd_v":1.9,"f_clk_hz":1e6,"t_ramp_s":5e-7,"waveform":"sine","cells":[{"name":"q2_fredkin","r_on_ohm":32478.6,"c_eff_f":6.95e-14,"e_adiab_j":2.1e-16,"e_leak_j":4.6e-17,"e_nonadiab_j":1.25e-14,"phase_err_deg":0.02,"spice_ref_err_pct":0.2,"ledger_residual_pct":0.1}]}"#;
        assert!(parse_engine1_char_json(base_json).is_err());
        let ambig = base_json.replace(
            "\"waveform\":\"sine\",",
            "\"waveform\":\"sine\",\"scope\":\"per phase stage (not full cell)\",",
        );
        assert!(parse_engine1_char_json(&ambig).is_err());
    }
}
