use super::asta_types::{AstaBalance, AstaCorner, AstaGalsCdc, AstaInput, AstaNode, AstaResonantQ};
use super::asta_validate::validate_asta_consistency;
use crate::Result;
use crate::osc_screen::CornerKind;
use serde::Deserialize;
use serde::de::{self, DeserializeSeed, MapAccess, SeqAccess, Visitor};
use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::fs::{self, File};
use std::io::{self, Read};

#[doc = "Maximum permitted input byte size for recant.asta.v1 JSON files and stdin (4 MiB)."]
pub const MAX_ASTA_BYTES: u64 = 4 * 1024 * 1024;
const EXPECTED_SCHEMA: &str = "recant.asta.v1";

#[derive(Clone, Copy)]
enum ExpectShape {
    Any,
    Root,
    Object,
    ArrayOfObjects,
}

struct StrictShapeSeed(ExpectShape);

impl<'de> DeserializeSeed<'de> for StrictShapeSeed {
    type Value = ();

    fn deserialize<D>(self, deserializer: D) -> std::result::Result<(), D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        deserializer.deserialize_any(StrictShapeVisitor(self.0))
    }
}

struct StrictShapeVisitor(ExpectShape);

impl StrictShapeVisitor {
    fn expecting_str(&self) -> &'static str {
        match self.0 {
            ExpectShape::Any => "JSON value",
            ExpectShape::Root => "top-level recant.asta.v1 JSON object",
            ExpectShape::Object => "JSON object",
            ExpectShape::ArrayOfObjects => "JSON array of objects",
        }
    }
}

impl<'de> Visitor<'de> for StrictShapeVisitor {
    type Value = ();

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.expecting_str())
    }

    fn visit_bool<E: de::Error>(self, _: bool) -> std::result::Result<(), E> {
        match self.0 {
            ExpectShape::Any => Ok(()),
            _ => Err(E::custom(format!("expected {}", self.expecting_str()))),
        }
    }

    fn visit_i64<E: de::Error>(self, _: i64) -> std::result::Result<(), E> {
        self.visit_bool(false)
    }

    fn visit_u64<E: de::Error>(self, _: u64) -> std::result::Result<(), E> {
        self.visit_bool(false)
    }

    fn visit_f64<E: de::Error>(self, _: f64) -> std::result::Result<(), E> {
        self.visit_bool(false)
    }

    fn visit_str<E: de::Error>(self, _: &str) -> std::result::Result<(), E> {
        self.visit_bool(false)
    }

    fn visit_unit<E: de::Error>(self) -> std::result::Result<(), E> {
        self.visit_bool(false)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> std::result::Result<(), A::Error> {
        let elem_shape = match self.0 {
            ExpectShape::Any => ExpectShape::Any,
            ExpectShape::ArrayOfObjects => ExpectShape::Object,
            ExpectShape::Root | ExpectShape::Object => {
                return Err(de::Error::custom(
                    "positional JSON array rejected where object is required",
                ));
            }
        };
        while seq
            .next_element_seed(StrictShapeSeed(elem_shape))?
            .is_some()
        {}
        Ok(())
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> std::result::Result<(), A::Error> {
        if matches!(self.0, ExpectShape::ArrayOfObjects) {
            return Err(de::Error::custom(
                "expected JSON array of objects, found JSON object",
            ));
        }
        let mut seen = HashSet::new();
        while let Some(key) = map.next_key::<String>()? {
            if !seen.insert(key.clone()) {
                return Err(de::Error::custom(format!("duplicate JSON key {key:?}")));
            }
            let child = if matches!(self.0, ExpectShape::Root) {
                match key.as_str() {
                    "balance" | "resonant_q" => ExpectShape::Object,
                    "corners" | "gals_cdc" | "violations" => ExpectShape::ArrayOfObjects,
                    _ => ExpectShape::Any,
                }
            } else {
                ExpectShape::Any
            };
            map.next_value_seed(StrictShapeSeed(child))?;
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawBalance {
    raw_delta_c_over_c: f64,
    post_trim_delta_c_over_c: f64,
    q_coupled_lock_margin_frac: f64,
    data_modulation_frac: f64,
    trim_codes: [u32; 4],
    trimmed_cap_f: [f64; 4],
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawResonantQ {
    total_tank_cap_f: f64,
    logic_energy_j_per_op: Option<f64>,
    worst_corner_leakage_j_per_op: Option<f64>,
    tank_loss_j_per_op: Option<f64>,
    sustainer_overhead_j_per_op: Option<f64>,
    total_energy_j_per_op: Option<f64>,
    q_breakeven: Option<f64>,
    cmos_advantage_x: f64,
    #[serde(default)]
    loaded_resonance_hz: Option<[f64; 4]>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawCorner {
    corner: String,
    temp_c: f64,
    worst_tau_node_s: f64,
    worst_rc_to_tramp: f64,
    worst_voltage_err_frac: f64,
    worst_hold_slack_s: f64,
    worst_recovery_slack_s: f64,
    critical_wire_id: usize,
    dynamic_energy_j_per_cycle: f64,
    leakage_energy_j_per_cycle: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawGalsCdc {
    name: String,
    sync_slack_s: f64,
    required_fifo_depth: usize,
    configured_fifo_depth: usize,
    passed: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawViolation {
    kind: String,
    detail: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawAsta {
    schema: String,
    name: String,
    node: String,
    provenance: String,
    passed: bool,
    #[serde(default)]
    arithmetic: Option<String>,
    balance: RawBalance,
    phase_skew_s: f64,
    worst_crosstalk_ratio: f64,
    resonant_q: RawResonantQ,
    corners: Vec<RawCorner>,
    #[serde(default)]
    gals_cdc: Vec<RawGalsCdc>,
    #[serde(default)]
    violations: Vec<RawViolation>,
}

fn check_non_neg(label: &str, v: f64) -> Result<f64> {
    if !v.is_finite() || v < 0.0 {
        return Err(format!("invalid A-STA {label}={v} (must be finite >= 0)"));
    }
    Ok(v)
}

fn check_pos(label: &str, v: f64) -> Result<f64> {
    if !v.is_finite() || v <= 0.0 {
        return Err(format!("invalid A-STA {label}={v} (must be finite > 0)"));
    }
    Ok(v)
}

fn validate_balance(raw: &RawBalance) -> Result<AstaBalance> {
    for (i, c) in raw.trimmed_cap_f.iter().enumerate() {
        check_pos(&format!("balance.trimmed_cap_f[{i}]"), *c)?;
    }
    Ok(AstaBalance {
        raw_delta_c_over_c: check_non_neg("balance.raw_delta_c_over_c", raw.raw_delta_c_over_c)?,
        post_trim_delta_c_over_c: check_non_neg(
            "balance.post_trim_delta_c_over_c",
            raw.post_trim_delta_c_over_c,
        )?,
        q_coupled_lock_margin_frac: check_non_neg(
            "balance.q_coupled_lock_margin_frac",
            raw.q_coupled_lock_margin_frac,
        )?,
        data_modulation_frac: check_non_neg(
            "balance.data_modulation_frac",
            raw.data_modulation_frac,
        )?,
        trim_codes: raw.trim_codes,
        trimmed_cap_f: raw.trimmed_cap_f,
    })
}

fn validate_resonant_q(rq: &RawResonantQ) -> Result<AstaResonantQ> {
    if let Some(freqs) = rq.loaded_resonance_hz {
        for (i, f) in freqs.iter().enumerate() {
            check_pos(&format!("resonant_q.loaded_resonance_hz[{i}]"), *f)?;
        }
    }
    Ok(AstaResonantQ {
        total_tank_cap_f: check_pos("resonant_q.total_tank_cap_f", rq.total_tank_cap_f)?,
        logic_energy_j_per_op: check_non_neg(
            "resonant_q.logic_energy_j_per_op",
            rq.logic_energy_j_per_op
                .ok_or("missing finite resonant_q.logic_energy_j_per_op")?,
        )?,
        worst_corner_leakage_j_per_op: check_non_neg(
            "resonant_q.worst_corner_leakage_j_per_op",
            rq.worst_corner_leakage_j_per_op
                .ok_or("missing finite resonant_q.worst_corner_leakage_j_per_op")?,
        )?,
        tank_loss_j_per_op: check_non_neg(
            "resonant_q.tank_loss_j_per_op",
            rq.tank_loss_j_per_op
                .ok_or("missing finite resonant_q.tank_loss_j_per_op")?,
        )?,
        sustainer_overhead_j_per_op: check_non_neg(
            "resonant_q.sustainer_overhead_j_per_op",
            rq.sustainer_overhead_j_per_op
                .ok_or("missing finite resonant_q.sustainer_overhead_j_per_op")?,
        )?,
        total_energy_j_per_op: check_pos(
            "resonant_q.total_energy_j_per_op",
            rq.total_energy_j_per_op
                .ok_or("missing finite resonant_q.total_energy_j_per_op")?,
        )?,
        q_breakeven: check_pos(
            "resonant_q.q_breakeven",
            rq.q_breakeven
                .ok_or("missing finite resonant_q.q_breakeven")?,
        )?,
        cmos_advantage_x: check_pos("resonant_q.cmos_advantage_x", rq.cmos_advantage_x)?,
        loaded_resonance_hz: rq.loaded_resonance_hz,
    })
}

fn validate_corners(raw_corners: Vec<RawCorner>) -> Result<[AstaCorner; 3]> {
    let mut corner_map = BTreeMap::new();
    for raw_c in raw_corners {
        let corner = CornerKind::parse(&raw_c.corner)?;
        if !raw_c.temp_c.is_finite() || !(-55.0..=175.0).contains(&raw_c.temp_c) {
            return Err(format!(
                "invalid A-STA corner {} temp_c={} outside [-55, 175] C",
                corner.as_str(),
                raw_c.temp_c
            ));
        }
        if !raw_c.worst_hold_slack_s.is_finite() || !raw_c.worst_recovery_slack_s.is_finite() {
            return Err(format!(
                "non-finite hold or recovery slack at A-STA corner {}",
                corner.as_str()
            ));
        }
        let validated = AstaCorner {
            corner,
            temp_c: raw_c.temp_c,
            worst_tau_node_s: check_non_neg("corner.worst_tau_node_s", raw_c.worst_tau_node_s)?,
            worst_rc_to_tramp: check_non_neg("corner.worst_rc_to_tramp", raw_c.worst_rc_to_tramp)?,
            worst_voltage_err_frac: check_non_neg(
                "corner.worst_voltage_err_frac",
                raw_c.worst_voltage_err_frac,
            )?,
            worst_hold_slack_s: raw_c.worst_hold_slack_s,
            worst_recovery_slack_s: raw_c.worst_recovery_slack_s,
            critical_wire_id: raw_c.critical_wire_id,
            dynamic_energy_j_per_cycle: check_non_neg(
                "corner.dynamic_energy_j_per_cycle",
                raw_c.dynamic_energy_j_per_cycle,
            )?,
            leakage_energy_j_per_cycle: check_non_neg(
                "corner.leakage_energy_j_per_cycle",
                raw_c.leakage_energy_j_per_cycle,
            )?,
        };
        if corner_map.insert(corner, validated).is_some() {
            return Err(format!("duplicate A-STA corner {}", corner.as_str()));
        }
    }
    let tt = corner_map
        .remove(&CornerKind::Tt)
        .ok_or("missing required A-STA corner TT")?;
    let ss = corner_map
        .remove(&CornerKind::Ss)
        .ok_or("missing required A-STA corner SS")?;
    let ff = corner_map
        .remove(&CornerKind::Ff)
        .ok_or("missing required A-STA corner FF")?;
    Ok([tt, ss, ff])
}

#[doc = "Parse and fail-closed validate a recant.asta.v1 JSON payload."]
pub fn parse_asta_json(raw: &str) -> Result<AstaInput> {
    if raw.len() as u64 > MAX_ASTA_BYTES {
        return Err("A-STA JSON payload exceeds 4 MiB limit".into());
    }
    let mut de = serde_json::Deserializer::from_str(raw);
    StrictShapeSeed(ExpectShape::Root)
        .deserialize(&mut de)
        .map_err(|e| format!("invalid A-STA JSON: {e}"))?;
    de.end()
        .map_err(|e| format!("invalid trailing A-STA JSON: {e}"))?;
    let parsed: RawAsta =
        serde_json::from_str(raw).map_err(|e| format!("invalid A-STA JSON: {e}"))?;
    if parsed.schema != EXPECTED_SCHEMA {
        return Err(format!(
            "unsupported A-STA schema {:?}, expected {EXPECTED_SCHEMA:?}",
            parsed.schema
        ));
    }
    let name = parsed.name.trim().to_owned();
    if name.is_empty() {
        return Err("A-STA macro name must not be empty".into());
    }
    let node = AstaNode::parse(&parsed.node)?;
    let provenance = parsed.provenance.trim().to_owned();
    if provenance.is_empty() {
        return Err("A-STA provenance must not be empty".into());
    }
    if !parsed.passed {
        return Err(format!(
            "A-STA report {name:?} did not pass signoff (passed=false)"
        ));
    }
    if let Some(first) = parsed.violations.first() {
        return Err(format!(
            "A-STA report {name:?} contains signoff violation {}: {}",
            first.kind, first.detail
        ));
    }
    let balance = validate_balance(&parsed.balance)?;
    let phase_skew_s = check_non_neg("phase_skew_s", parsed.phase_skew_s)?;
    let worst_crosstalk_ratio =
        check_non_neg("worst_crosstalk_ratio", parsed.worst_crosstalk_ratio)?;
    let resonant_q = validate_resonant_q(&parsed.resonant_q)?;
    let corners = validate_corners(parsed.corners)?;
    let mut gals_cdc = Vec::with_capacity(parsed.gals_cdc.len());
    for g in parsed.gals_cdc {
        let link_name = g.name.trim().to_owned();
        if link_name.is_empty() {
            return Err("A-STA gals_cdc entry name must not be empty".into());
        }
        if !g.sync_slack_s.is_finite() {
            return Err(format!(
                "non-finite sync_slack_s in A-STA gals_cdc link {link_name:?}"
            ));
        }
        if !g.passed {
            return Err(format!("A-STA gals_cdc link {link_name:?} failed signoff"));
        }
        gals_cdc.push(AstaGalsCdc {
            name: link_name,
            sync_slack_s: g.sync_slack_s,
            required_fifo_depth: g.required_fifo_depth,
            configured_fifo_depth: g.configured_fifo_depth,
            passed: g.passed,
        });
    }
    let asta = AstaInput {
        name,
        node,
        provenance,
        arithmetic: parsed.arithmetic,
        balance,
        phase_skew_s,
        worst_crosstalk_ratio,
        resonant_q,
        corners,
        gals_cdc,
    };
    validate_asta_consistency(&asta)?;
    Ok(asta)
}

#[doc = "Read and validate recant.asta.v1 JSON from a regular file path or stdin (`-`), bounded to 4 MiB."]
pub fn read_asta_input(path: &str) -> Result<AstaInput> {
    let text = if path == "-" {
        let mut buf = String::new();
        io::stdin()
            .take(MAX_ASTA_BYTES + 1)
            .read_to_string(&mut buf)
            .map_err(|e| format!("failed to read stdin A-STA JSON: {e}"))?;
        if buf.len() as u64 > MAX_ASTA_BYTES {
            return Err("stdin A-STA JSON exceeds 4 MiB limit".into());
        }
        buf
    } else {
        let meta = fs::metadata(path).map_err(|e| format!("failed to stat {path}: {e}"))?;
        if !meta.is_file() {
            return Err(format!(
                "A-STA path {path} must be a regular file (refusing FIFO, directory or special file)"
            ));
        }
        if meta.len() > MAX_ASTA_BYTES {
            return Err(format!("A-STA file {path} exceeds 4 MiB limit"));
        }
        let file = File::open(path).map_err(|e| format!("failed to open {path}: {e}"))?;
        let mut buf = String::new();
        file.take(MAX_ASTA_BYTES + 1)
            .read_to_string(&mut buf)
            .map_err(|e| format!("failed to read {path}: {e}"))?;
        if buf.len() as u64 > MAX_ASTA_BYTES {
            return Err(format!("A-STA file {path} exceeds 4 MiB limit"));
        }
        buf
    };
    parse_asta_json(&text)
}
