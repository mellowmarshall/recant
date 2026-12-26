#![doc = "Element and `.subckt` / `X...` header parsers backing [`crate::audit_parse`]."]

use crate::audit_parse::{
    ParsedCircuit, ParsedFet, ParsedPassive, ParsedResistor, ParsedSubcktCall, ParsedVoltage,
    parse_spice_number,
};

pub(crate) fn is_params_keyword(tok: &str) -> bool {
    tok.get(..7)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("params:"))
}

pub(crate) fn extract_subckt_ports(tail: &[&str]) -> Vec<String> {
    let mut ports = Vec::new();
    for (idx, &tok) in tail.iter().enumerate() {
        if is_params_keyword(tok) || tok.contains('=') {
            break;
        }
        if let Some(&next) = tail.get(idx + 1)
            && (next == "=" || next.starts_with('='))
        {
            break;
        }
        ports.push(tok.to_ascii_lowercase());
    }
    ports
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

fn parse_subckt_call(words: &[&str], out: &mut ParsedCircuit) {
    let head = words[0];
    let mut end = words[1..]
        .iter()
        .position(|w| is_params_keyword(w))
        .map_or(words.len(), |pos| pos + 1);
    loop {
        if end > 1 && words[end - 1].contains('=') {
            if words[end - 1].starts_with('=') && end > 2 {
                end -= 2;
            } else {
                end -= 1;
            }
        } else if end > 3 && words[end - 2] == "=" {
            end -= 3;
        } else if end > 2 && words[end - 2].ends_with('=') {
            end -= 2;
        } else {
            break;
        }
    }
    if end < 3 {
        out.malformed.push((
            head.to_string(),
            format!("subcircuit instance has {end} tokens, need >= 3"),
        ));
        return;
    }
    let target = words[end - 1].to_ascii_lowercase();
    let nodes = words[1..end - 1]
        .iter()
        .map(|w| w.to_ascii_lowercase())
        .collect();
    out.subckt_calls.push(ParsedSubcktCall {
        inst: head.to_string(),
        target,
        nodes,
    });
}

pub(crate) fn parse_element(line: &str, out: &mut ParsedCircuit) {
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
        'x' => parse_subckt_call(&words, out),
        _ => {}
    }
}
