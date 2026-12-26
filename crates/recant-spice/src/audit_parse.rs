#![doc = "Lightweight pure-Rust SPICE subcircuit and deck parser for structural audits."]

use std::collections::BTreeSet;

use crate::audit_parse_elem::{extract_subckt_ports, parse_element};

#[doc = "A parsed MOSFET or OSDI FinFET instance (`M*` or `N*`)."]
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ParsedFet {
    pub(crate) name: String,
    pub(crate) d: String,
    pub(crate) g: String,
    pub(crate) s: String,
    pub(crate) b: String,
    pub(crate) model: String,
    pub(crate) l_m: Option<f64>,
    pub(crate) w_m: Option<f64>,
    pub(crate) nfin: Option<f64>,
    pub(crate) param_errors: Vec<String>,
}

#[doc = "A parsed voltage source (`V*`)."]
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ParsedVoltage {
    pub(crate) name: String,
    pub(crate) pos: String,
    pub(crate) neg: String,
    pub(crate) is_zero_dc: bool,
}

#[doc = "A parsed resistor (`R*`)."]
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ParsedResistor {
    pub(crate) a: String,
    pub(crate) b: String,
    pub(crate) ohms: Option<f64>,
}

#[doc = "A parsed two-terminal passive element (`C*` or `L*`)."]
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ParsedPassive {
    pub(crate) a: String,
    pub(crate) b: String,
}

#[doc = "A parsed subcircuit call (`X*`)."]
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ParsedSubcktCall {
    pub(crate) inst: String,
    pub(crate) target: String,
    pub(crate) nodes: Vec<String>,
}

#[doc = "A parsed SPICE circuit scope (top-level deck or `.subckt` block)."]
#[derive(Debug, Clone, Default)]
pub(crate) struct ParsedCircuit {
    pub(crate) id: usize,
    pub(crate) parent_id: usize,
    pub(crate) subcircuit: Option<String>,
    pub(crate) ports: Vec<String>,
    pub(crate) fets: Vec<ParsedFet>,
    pub(crate) voltages: Vec<ParsedVoltage>,
    pub(crate) resistors: Vec<ParsedResistor>,
    pub(crate) capacitors: Vec<ParsedPassive>,
    pub(crate) inductors: Vec<ParsedPassive>,
    pub(crate) subckt_calls: Vec<ParsedSubcktCall>,
    pub(crate) malformed: Vec<(String, String)>,
}

impl ParsedCircuit {
    pub(crate) fn is_empty(&self) -> bool {
        self.fets.is_empty()
            && self.voltages.is_empty()
            && self.resistors.is_empty()
            && self.capacitors.is_empty()
            && self.inductors.is_empty()
            && self.subckt_calls.is_empty()
            && self.malformed.is_empty()
            && self.ports.is_empty()
    }
}

#[doc = "All scopes parsed from a SPICE text (top-level deck and every `.subckt` block)."]
#[derive(Debug, Clone, Default)]
pub(crate) struct ParsedDeck {
    pub(crate) top: ParsedCircuit,
    pub(crate) subckts: Vec<ParsedCircuit>,
    pub(crate) globals: Vec<String>,
}

#[doc = "Parse a SPICE numeric literal with optional SI scale suffix."]
pub(crate) fn parse_spice_number(raw: &str) -> Option<f64> {
    let s = raw.trim().to_ascii_lowercase();
    if s.is_empty() {
        return None;
    }
    let bytes = s.as_bytes();
    let mut i = 0usize;
    if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
        i += 1;
    }
    let mut has_digit = false;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        has_digit = true;
        i += 1;
    }
    if i < bytes.len() && bytes[i] == b'.' {
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            has_digit = true;
            i += 1;
        }
    }
    if !has_digit {
        return None;
    }
    if i < bytes.len() && bytes[i] == b'e' {
        let save = i;
        i += 1;
        if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
            i += 1;
        }
        let exp_start = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        if i == exp_start {
            i = save;
        }
    }
    let base: f64 = s[..i].parse().ok()?;
    let suffix = &s[i..];
    if !suffix.bytes().all(|b| b.is_ascii_alphabetic()) {
        return None;
    }
    let scale = if suffix.is_empty() || suffix == "v" || suffix == "ohm" || suffix == "ohms" {
        1.0
    } else if suffix.starts_with("meg") {
        1e6
    } else if suffix.starts_with("mil") {
        25.4e-6
    } else {
        match suffix.as_bytes()[0] {
            b't' => 1e12,
            b'g' => 1e9,
            b'k' => 1e3,
            b'm' => 1e-3,
            b'u' => 1e-6,
            b'n' => 1e-9,
            b'p' => 1e-12,
            b'f' => 1e-15,
            b'a' => 1e-18,
            _ => return None,
        }
    };
    let val = base * scale;
    val.is_finite().then_some(val)
}

fn strip_inline_comments(raw: &str) -> &str {
    let mut cut = raw.len();
    if let Some(i) = raw.find(';') {
        cut = cut.min(i);
    }
    let bytes = raw.as_bytes();
    for i in 0..cut {
        if bytes[i] == b'$' && (i == 0 || bytes[i - 1].is_ascii_whitespace()) {
            cut = i;
            break;
        }
    }
    raw[..cut].trim()
}

fn logical_lines(text: &str) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for raw in text.lines() {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with('*') {
            continue;
        }
        if let Some(cont) = trimmed.strip_prefix('+') {
            let cleaned = strip_inline_comments(cont);
            if !cleaned.is_empty()
                && let Some(prev) = lines.last_mut()
            {
                prev.push(' ');
                prev.push_str(cleaned);
            }
        } else {
            let cleaned = strip_inline_comments(trimmed);
            if !cleaned.is_empty() {
                lines.push(cleaned.to_string());
            }
        }
    }
    lines
}

#[doc = "Parse a SPICE deck or subcircuit text into top-level and all `.subckt` scopes."]
pub(crate) fn parse_deck(text: &str) -> ParsedDeck {
    let mut top = ParsedCircuit::default();
    let mut subckts: Vec<ParsedCircuit> = Vec::new();
    let mut globals: Vec<String> = Vec::new();
    let mut stack: Vec<ParsedCircuit> = Vec::new();
    let mut next_id = 1usize;
    let mut in_control = false;
    for line in logical_lines(text) {
        let words: Vec<&str> = line.split_whitespace().collect();
        let Some(&head) = words.first() else {
            continue;
        };
        if head.eq_ignore_ascii_case(".control") {
            in_control = true;
            continue;
        }
        if head.eq_ignore_ascii_case(".endc") {
            in_control = false;
            continue;
        }
        if in_control {
            continue;
        }
        if head.eq_ignore_ascii_case(".global") {
            for &g in &words[1..] {
                globals.push(g.to_ascii_lowercase());
            }
            continue;
        }
        if head.eq_ignore_ascii_case(".subckt") {
            let parent_id = stack.last().map_or(0, |s| s.id);
            let mut sc = ParsedCircuit {
                id: next_id,
                parent_id,
                ..ParsedCircuit::default()
            };
            next_id += 1;
            if let Some(&name) = words.get(1) {
                sc.subcircuit = Some(name.to_string());
                let mut seen_ports = BTreeSet::new();
                for port in extract_subckt_ports(&words[2..]) {
                    if !seen_ports.insert(port.clone()) {
                        sc.malformed.push((
                            name.to_string(),
                            format!("duplicate formal port '{port}' in .subckt '{name}'"),
                        ));
                    }
                    sc.ports.push(port);
                }
            } else {
                sc.malformed
                    .push((".subckt".to_string(), "missing subcircuit name".to_string()));
            }
            stack.push(sc);
            continue;
        }
        if head.eq_ignore_ascii_case(".ends") {
            if let Some(mut sc) = stack.pop() {
                if let (Some(&end_name), Some(open_name)) = (words.get(1), sc.subcircuit.as_deref())
                    && !end_name.eq_ignore_ascii_case(open_name)
                {
                    sc.malformed.push((
                        open_name.to_string(),
                        format!(".ends name '{end_name}' does not match .subckt '{open_name}'"),
                    ));
                }
                subckts.push(sc);
            } else {
                top.malformed
                    .push((".ends".to_string(), "unmatched .ends directive".to_string()));
            }
            continue;
        }
        if head.starts_with('.') {
            continue;
        }
        let target = stack.last_mut().unwrap_or(&mut top);
        parse_element(&line, target);
    }
    while let Some(mut sc) = stack.pop() {
        let name = sc
            .subcircuit
            .clone()
            .unwrap_or_else(|| "<unnamed>".to_string());
        sc.malformed
            .push((name, "unclosed .subckt block (missing .ends)".to_string()));
        subckts.push(sc);
    }
    ParsedDeck {
        top,
        subckts,
        globals,
    }
}
