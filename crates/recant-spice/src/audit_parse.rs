#![doc = "Lightweight pure-Rust SPICE subcircuit and deck parser for structural audits."]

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
    pub(crate) nodes: Vec<String>,
}

#[doc = "A parsed SPICE circuit scope (top-level deck or `.subckt` block)."]
#[derive(Debug, Clone, Default)]
pub(crate) struct ParsedCircuit {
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

fn is_waveform_token(tok: &str) -> bool {
    let lo = tok.to_ascii_lowercase();
    lo.starts_with("pwl")
        || lo.starts_with("pulse")
        || lo.starts_with("sin")
        || lo.starts_with("exp")
        || lo.starts_with("sffm")
        || lo.starts_with("am")
        || lo == "ac"
}

fn parse_voltage(words: &[&str], out: &mut ParsedCircuit) {
    if words.len() < 4 {
        out.malformed.push((
            words[0].to_string(),
            format!("voltage source has {} tokens, need >= 4", words.len()),
        ));
        return;
    }
    let spec = &words[3..];
    let has_wave = spec.iter().any(|w| is_waveform_token(w));
    let is_zero_dc = if has_wave {
        false
    } else {
        let val_tok = if spec[0].eq_ignore_ascii_case("dc") {
            spec.get(1).copied()
        } else {
            Some(spec[0])
        };
        match val_tok.and_then(parse_spice_number) {
            Some(v) => v.abs() == 0.0,
            None => {
                out.malformed.push((
                    words[0].to_string(),
                    format!("invalid voltage value {:?}", val_tok.unwrap_or("")),
                ));
                false
            }
        }
    };
    out.voltages.push(ParsedVoltage {
        name: words[0].to_string(),
        pos: words[1].to_ascii_lowercase(),
        neg: words[2].to_ascii_lowercase(),
        is_zero_dc,
    });
}

fn parse_fet(words: &[&str], out: &mut ParsedCircuit) {
    if words.len() < 6 {
        out.malformed.push((
            words[0].to_string(),
            format!("transistor has {} tokens, need >= 6", words.len()),
        ));
        return;
    }
    let mut fet = ParsedFet {
        name: words[0].to_string(),
        d: words[1].to_ascii_lowercase(),
        g: words[2].to_ascii_lowercase(),
        s: words[3].to_ascii_lowercase(),
        b: words[4].to_ascii_lowercase(),
        model: words[5].to_ascii_lowercase(),
        l_m: None,
        w_m: None,
        nfin: None,
        param_errors: Vec::new(),
    };
    for &tok in &words[6..] {
        let Some((k, v)) = tok.split_once('=') else {
            continue;
        };
        if k.eq_ignore_ascii_case("l") {
            match parse_spice_number(v) {
                Some(val) => fet.l_m = Some(val),
                None => fet.param_errors.push(format!("invalid L={v}")),
            }
        } else if k.eq_ignore_ascii_case("w") {
            match parse_spice_number(v) {
                Some(val) => fet.w_m = Some(val),
                None => fet.param_errors.push(format!("invalid W={v}")),
            }
        } else if k.eq_ignore_ascii_case("nfin") {
            match parse_spice_number(v) {
                Some(val) => fet.nfin = Some(val),
                None => fet.param_errors.push(format!("invalid nfin={v}")),
            }
        }
    }
    out.fets.push(fet);
}

fn parse_two_terminal_value(
    head: &str,
    kind: &str,
    tok: &str,
    out: &mut ParsedCircuit,
) -> Option<f64> {
    match parse_spice_number(tok) {
        Some(v) if v.is_finite() && v >= 0.0 => Some(v),
        _ => {
            out.malformed.push((
                head.to_string(),
                format!("invalid or negative {kind} value {tok:?}"),
            ));
            None
        }
    }
}

fn parse_element(line: &str, out: &mut ParsedCircuit) {
    let words: Vec<&str> = line.split_whitespace().collect();
    let Some(&head) = words.first() else {
        return;
    };
    let Some(first) = head.chars().next() else {
        return;
    };
    match first.to_ascii_lowercase() {
        'm' | 'n' => parse_fet(&words, out),
        'v' => parse_voltage(&words, out),
        'r' => {
            if words.len() < 4 {
                out.malformed.push((
                    head.to_string(),
                    format!("resistor has {} tokens, need >= 4", words.len()),
                ));
                return;
            }
            let ohms = parse_two_terminal_value(head, "resistor", words[3], out);
            out.resistors.push(ParsedResistor {
                a: words[1].to_ascii_lowercase(),
                b: words[2].to_ascii_lowercase(),
                ohms,
            });
        }
        'c' => {
            if words.len() < 4 {
                out.malformed.push((
                    head.to_string(),
                    format!("capacitor has {} tokens, need >= 4", words.len()),
                ));
                return;
            }
            let _ = parse_two_terminal_value(head, "capacitor", words[3], out);
            out.capacitors.push(ParsedPassive {
                a: words[1].to_ascii_lowercase(),
                b: words[2].to_ascii_lowercase(),
            });
        }
        'l' => {
            if words.len() < 4 {
                out.malformed.push((
                    head.to_string(),
                    format!("inductor has {} tokens, need >= 4", words.len()),
                ));
                return;
            }
            let _ = parse_two_terminal_value(head, "inductor", words[3], out);
            out.inductors.push(ParsedPassive {
                a: words[1].to_ascii_lowercase(),
                b: words[2].to_ascii_lowercase(),
            });
        }
        'x' => {
            let mut end = words.len();
            while end > 1 && words[end - 1].contains('=') {
                end -= 1;
            }
            if end < 3 {
                out.malformed.push((
                    head.to_string(),
                    format!("subcircuit instance has {} tokens, need >= 3", end),
                ));
                return;
            }
            let nodes = words[1..end - 1]
                .iter()
                .map(|w| w.to_ascii_lowercase())
                .collect();
            out.subckt_calls.push(ParsedSubcktCall { nodes });
        }
        _ => {}
    }
}

#[doc = "Parse a SPICE deck or subcircuit text into top-level and all `.subckt` scopes."]
pub(crate) fn parse_deck(text: &str) -> ParsedDeck {
    let mut top = ParsedCircuit::default();
    let mut subckts: Vec<ParsedCircuit> = Vec::new();
    let mut stack: Vec<ParsedCircuit> = Vec::new();
    let mut in_control = false;
    for line in logical_lines(text) {
        let lower = line.to_ascii_lowercase();
        if lower.starts_with(".control") {
            in_control = true;
            continue;
        }
        if lower.starts_with(".endc") {
            in_control = false;
            continue;
        }
        if in_control {
            continue;
        }
        if lower.starts_with(".subckt") {
            let words: Vec<&str> = line.split_whitespace().collect();
            let mut sc = ParsedCircuit::default();
            if let Some(&name) = words.get(1) {
                sc.subcircuit = Some(name.to_string());
                sc.ports = words[2..]
                    .iter()
                    .take_while(|w| !w.contains('='))
                    .map(|w| w.to_ascii_lowercase())
                    .collect();
            } else {
                sc.malformed
                    .push((".subckt".to_string(), "missing subcircuit name".to_string()));
            }
            stack.push(sc);
            continue;
        }
        if lower.starts_with(".ends") {
            if let Some(sc) = stack.pop() {
                subckts.push(sc);
            } else {
                top.malformed
                    .push((".ends".to_string(), "unmatched .ends directive".to_string()));
            }
            continue;
        }
        if lower.starts_with('.') {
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
    ParsedDeck { top, subckts }
}
