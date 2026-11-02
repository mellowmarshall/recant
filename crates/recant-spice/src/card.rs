//! ASAP7 HSPICE BSIM-CMG (level 72) model cards to ngspice OSDI form.
//!
//! The ASAP7 cards are written for BSIM-CMG 107; the OSDI model is compiled
//! from BSIM-CMG 111. Parameters the 111 code does not declare are dropped
//! and reported, so the caller can record the fidelity gap.

use std::collections::BTreeSet;

/// The result of converting a card file.
#[derive(Debug, Clone, PartialEq)]
pub struct Converted {
    /// The converted model library, one `.model NAME bsimcmg_va` per card.
    pub lib: String,
    /// The number of models converted.
    pub models: usize,
    /// Parameters dropped because the OSDI model does not declare them.
    pub dropped: BTreeSet<String>,
}

/// The parameter names a BSIM-CMG Verilog-A parameter include declares: the
/// first argument of every backquoted macro call, as in `` `MPRco(U0, ...) ``.
pub fn declared_params(params_include: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut rest = params_include;
    while let Some(i) = rest.find('`') {
        rest = &rest[i + 1..];
        let macro_end = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(rest.len());
        let after = rest[macro_end..].trim_start();
        if macro_end == 0 || !after.starts_with('(') {
            continue;
        }
        let arg = after[1..].trim_start();
        let end = arg
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(arg.len());
        if end > 0 && arg[end..].trim_start().starts_with(',') {
            out.insert(arg[..end].to_ascii_lowercase());
        }
    }
    out
}

/// Convert every `.model NAME nmos|pmos ...` card in `hspice` (any case) to
/// `.model NAME bsimcmg_va type=1|-1` with the parameters in `valid`.
/// `level` is dropped silently; other undeclared parameters are reported.
pub fn convert(valid: &BTreeSet<String>, hspice: &str) -> Converted {
    let text = hspice.to_ascii_lowercase();
    let mut lib = String::from("* ASAP7 BSIM-CMG cards converted for ngspice OSDI (bsimcmg_va).\n");
    let mut models = 0;
    let mut dropped = BTreeSet::new();
    for block in model_blocks(&text) {
        let body = block.replace("\n+", " ");
        let mut words = body[".model ".len()..].split_whitespace();
        let (Some(name), Some(kind)) = (words.next(), words.next()) else {
            continue;
        };
        let ty = match kind {
            "nmos" => "1",
            "pmos" => "-1",
            _ => continue,
        };
        let mut kept = Vec::new();
        for (k, v) in assignments(&body) {
            if k == "level" {
                continue;
            }
            if valid.contains(&k) {
                kept.push(format!("{k}={v}"));
            } else {
                dropped.insert(k);
            }
        }
        lib.push_str(&format!(
            ".model {name} bsimcmg_va type={ty}\n+ {}\n",
            kept.join("\n+ ")
        ));
        models += 1;
    }
    Converted {
        lib,
        models,
        dropped,
    }
}

/// The text from each line that starts with `.model ` up to the next one.
fn model_blocks(text: &str) -> Vec<&str> {
    let mut starts: Vec<usize> = text
        .match_indices("\n.model ")
        .map(|(i, _)| i + 1)
        .collect();
    if text.starts_with(".model ") {
        starts.insert(0, 0);
    }
    starts
        .iter()
        .enumerate()
        .map(|(n, &s)| &text[s..starts.get(n + 1).copied().unwrap_or(text.len())])
        .collect()
}

/// `key = value` pairs in a card, in order: a word, `=`, and a value with no
/// space or `=` (spaces around `=` allowed).
fn assignments(s: &str) -> Vec<(String, String)> {
    let mut toks: Vec<&str> = Vec::new();
    for word in s.split_whitespace() {
        let mut cur = word;
        while let Some(i) = cur.find('=') {
            if i > 0 {
                toks.push(&cur[..i]);
            }
            toks.push("=");
            cur = &cur[i + 1..];
        }
        if !cur.is_empty() {
            toks.push(cur);
        }
    }
    let mut out = Vec::new();
    let mut i = 0;
    while i + 2 < toks.len() {
        if toks[i + 1] == "=" && toks[i + 2] != "=" && is_word(toks[i]) {
            out.push((toks[i].to_string(), toks[i + 2].to_string()));
            i += 3;
        } else {
            i += 1;
        }
    }
    out
}

fn is_word(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Set `key=value` in the card of `model` in a converted library, replacing
/// an existing assignment or appending one. Returns `None` if the model is
/// missing.
pub fn set_param(lib: &str, model: &str, key: &str, value: &str) -> Option<String> {
    let (start, end) = card_span(lib, model)?;
    let card = &lib[start..end];
    let needle = format!("{key}=");
    let new_card = match card
        .lines()
        .position(|l| l.trim_start_matches("+ ").starts_with(&needle))
    {
        Some(n) => {
            card.lines()
                .enumerate()
                .map(|(i, l)| {
                    if i == n {
                        format!("+ {key}={value}")
                    } else {
                        l.to_string()
                    }
                })
                .collect::<Vec<_>>()
                .join("\n")
                + "\n"
        }
        None => format!("{}+ {key}={value}\n", card),
    };
    Some(format!("{}{}{}", &lib[..start], new_card, &lib[end..]))
}

/// The byte range of the card of `model` in a converted library.
fn card_span(lib: &str, model: &str) -> Option<(usize, usize)> {
    let head = format!(".model {model} ");
    let start = lib.find(&head)?;
    let end = lib[start + head.len()..]
        .find("\n.model ")
        .map_or(lib.len(), |i| start + head.len() + i + 1);
    Some((start, end))
}

/// The numeric value of `key` in the card of `model` in a converted library,
/// or `None` if the model or the assignment is missing or not a number.
pub fn param(lib: &str, model: &str, key: &str) -> Option<f64> {
    let (start, end) = card_span(lib, model)?;
    let needle = format!("{key}=");
    lib[start..end]
        .lines()
        .find_map(|l| l.trim_start_matches("+ ").strip_prefix(&needle))
        .and_then(|v| v.trim().parse().ok())
}
