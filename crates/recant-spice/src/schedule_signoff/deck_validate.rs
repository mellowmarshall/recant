//! Independent structural SPICE deck parser and validator for resonant
//! adiabatic schedule signoff netlists.

use std::collections::{BTreeMap, BTreeSet};

use super::SignoffError;

/// Structural summary produced by [`validate_deck`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeckSummary {
    /// Number of `.subckt`/`.ends` definitions.
    pub subckt_count: usize,
    /// Number of `X` subcircuit instances.
    pub instance_count: usize,
    /// Total resistor elements across top level and subcircuits.
    pub resistor_count: usize,
    /// Total capacitor elements across top level and subcircuits.
    pub capacitor_count: usize,
    /// Total inductor elements across top level and subcircuits.
    pub inductor_count: usize,
    /// Total voltage-controlled switch elements.
    pub switch_count: usize,
    /// Total `.meas` telemetry statements.
    pub meas_count: usize,
}

fn contains_non_finite_token(line: &str) -> bool {
    line.split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '.' && c != '-' && c != '+')
        .any(|tok| {
            let lower = tok.to_ascii_lowercase();
            matches!(
                lower.as_str(),
                "nan"
                    | "-nan"
                    | "+nan"
                    | "inf"
                    | "-inf"
                    | "+inf"
                    | "infinity"
                    | "-infinity"
                    | "+infinity"
            )
        })
}

fn parse_positive_value(raw: &str, elem: &str) -> Result<f64, SignoffError> {
    let val: f64 = raw.parse().map_err(|_| {
        SignoffError::DeckValidation(format!("unparseable value `{raw}` on {elem}"))
    })?;
    if !val.is_finite() || val <= 0.0 {
        return Err(SignoffError::DeckValidation(format!(
            "non-positive or non-finite value `{raw}` on {elem}"
        )));
    }
    Ok(val)
}

/// Structurally validate an emitted SPICE deck: balanced `.subckt`/`.ends`,
/// valid `X` instantiations, finite strictly positive `R`/`C`/`L` parameters,
/// zero `NaN`/`Inf`, `.ic`, `.tran`, `.meas`, and terminal `.end`.
pub fn validate_deck(deck: &str) -> Result<DeckSummary, SignoffError> {
    let mut subckts: BTreeMap<String, usize> = BTreeMap::new();
    let mut open_subckt: Option<(String, BTreeSet<String>)> = None;
    let mut top_elements: BTreeSet<String> = BTreeSet::new();
    let mut instances: Vec<(String, String, usize)> = Vec::new();
    let mut seen_tran = false;
    let mut seen_ic = false;
    let mut seen_end = false;
    let mut summary = DeckSummary {
        subckt_count: 0,
        instance_count: 0,
        resistor_count: 0,
        capacitor_count: 0,
        inductor_count: 0,
        switch_count: 0,
        meas_count: 0,
    };

    for (line_idx, raw_line) in deck.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('*') {
            continue;
        }
        if seen_end {
            return Err(SignoffError::DeckValidation(format!(
                "unexpected statement after .end at line {}",
                line_idx + 1
            )));
        }
        if contains_non_finite_token(line) {
            return Err(SignoffError::DeckValidation(format!(
                "non-finite numeric token at line {}: {line}",
                line_idx + 1
            )));
        }
        let tokens: Vec<&str> = line.split_whitespace().collect();
        let head = tokens[0].to_ascii_lowercase();
        match head.as_str() {
            ".subckt" => {
                if open_subckt.is_some() {
                    return Err(SignoffError::DeckValidation(format!(
                        "nested .subckt at line {}",
                        line_idx + 1
                    )));
                }
                if tokens.len() < 3 {
                    return Err(SignoffError::DeckValidation(format!(
                        "malformed .subckt at line {}",
                        line_idx + 1
                    )));
                }
                let name = tokens[1].to_ascii_lowercase();
                let pin_count = tokens[2..].iter().take_while(|t| !t.contains('=')).count();
                if pin_count == 0 {
                    return Err(SignoffError::DeckValidation(format!(
                        ".subckt `{name}` has zero pins"
                    )));
                }
                if subckts.insert(name.clone(), pin_count).is_some() {
                    return Err(SignoffError::DeckValidation(format!(
                        "duplicate .subckt `{name}`"
                    )));
                }
                summary.subckt_count += 1;
                open_subckt = Some((name, BTreeSet::new()));
            }
            ".ends" => {
                let Some((open_name, _)) = open_subckt.take() else {
                    return Err(SignoffError::DeckValidation(format!(
                        "orphan .ends at line {}",
                        line_idx + 1
                    )));
                };
                if let Some(close_name) = tokens.get(1)
                    && close_name.to_ascii_lowercase() != open_name
                {
                    return Err(SignoffError::DeckValidation(format!(
                        "mismatched .ends `{close_name}` for .subckt `{open_name}`"
                    )));
                }
            }
            ".tran" => {
                if open_subckt.is_some() {
                    return Err(SignoffError::DeckValidation(".tran inside .subckt".into()));
                }
                seen_tran = true;
            }
            ".ic" => {
                if open_subckt.is_some() {
                    return Err(SignoffError::DeckValidation(".ic inside .subckt".into()));
                }
                seen_ic = true;
            }
            ".meas" => {
                if open_subckt.is_some() {
                    return Err(SignoffError::DeckValidation(".meas inside .subckt".into()));
                }
                summary.meas_count += 1;
            }
            ".end" => {
                if open_subckt.is_some() {
                    return Err(SignoffError::DeckValidation(
                        ".end reached while .subckt is open".into(),
                    ));
                }
                seen_end = true;
            }
            ".option" | ".model" => {}
            _ => {
                let elem_id = tokens[0];
                let scope_set = match &mut open_subckt {
                    Some((_, set)) => set,
                    None => &mut top_elements,
                };
                if !scope_set.insert(elem_id.to_ascii_lowercase()) {
                    return Err(SignoffError::DeckValidation(format!(
                        "duplicate element `{elem_id}`"
                    )));
                }
                match elem_id.as_bytes().first().map(u8::to_ascii_uppercase) {
                    Some(b'R') => {
                        if tokens.len() < 4 || tokens[1].eq_ignore_ascii_case(tokens[2]) {
                            return Err(SignoffError::DeckValidation(format!(
                                "invalid resistor `{elem_id}`"
                            )));
                        }
                        parse_positive_value(tokens[3], elem_id)?;
                        summary.resistor_count += 1;
                    }
                    Some(b'C') => {
                        if tokens.len() < 4 || tokens[1].eq_ignore_ascii_case(tokens[2]) {
                            return Err(SignoffError::DeckValidation(format!(
                                "invalid capacitor `{elem_id}`"
                            )));
                        }
                        parse_positive_value(tokens[3], elem_id)?;
                        summary.capacitor_count += 1;
                    }
                    Some(b'L') => {
                        if tokens.len() < 4 || tokens[1].eq_ignore_ascii_case(tokens[2]) {
                            return Err(SignoffError::DeckValidation(format!(
                                "invalid inductor `{elem_id}`"
                            )));
                        }
                        parse_positive_value(tokens[3], elem_id)?;
                        summary.inductor_count += 1;
                    }
                    Some(b'S') => {
                        if tokens.len() < 6 {
                            return Err(SignoffError::DeckValidation(format!(
                                "invalid switch `{elem_id}`"
                            )));
                        }
                        summary.switch_count += 1;
                    }
                    Some(b'V') => {
                        if tokens.len() < 4 {
                            return Err(SignoffError::DeckValidation(format!(
                                "invalid voltage source `{elem_id}`"
                            )));
                        }
                    }
                    Some(b'X') => {
                        let non_param: Vec<&str> = tokens[1..]
                            .iter()
                            .copied()
                            .take_while(|t| !t.contains('='))
                            .collect();
                        if non_param.len() < 2 {
                            return Err(SignoffError::DeckValidation(format!(
                                "invalid subcircuit instance `{elem_id}`"
                            )));
                        }
                        let target = (*non_param.last().expect("non-empty")).to_ascii_lowercase();
                        let pins = non_param.len() - 1;
                        instances.push((elem_id.to_string(), target, pins));
                        summary.instance_count += 1;
                    }
                    _ => {
                        return Err(SignoffError::DeckValidation(format!(
                            "unsupported SPICE statement `{elem_id}`"
                        )));
                    }
                }
            }
        }
    }

    if let Some((unclosed, _)) = open_subckt {
        return Err(SignoffError::DeckValidation(format!(
            "unclosed .subckt `{unclosed}`"
        )));
    }
    if !seen_end {
        return Err(SignoffError::DeckValidation(
            "missing .end directive".into(),
        ));
    }
    if !seen_tran {
        return Err(SignoffError::DeckValidation(
            "missing .tran directive".into(),
        ));
    }
    if !seen_ic {
        return Err(SignoffError::DeckValidation("missing .ic directive".into()));
    }
    if summary.meas_count == 0 {
        return Err(SignoffError::DeckValidation(
            "deck contains zero .meas directives".into(),
        ));
    }
    for (inst, target, pins) in instances {
        let Some(&expected_pins) = subckts.get(&target) else {
            return Err(SignoffError::DeckValidation(format!(
                "instance `{inst}` references undefined .subckt `{target}`"
            )));
        };
        if pins != expected_pins {
            return Err(SignoffError::DeckValidation(format!(
                "instance `{inst}` passes {pins} pins to `{target}` (expected {expected_pins})"
            )));
        }
    }
    Ok(summary)
}
