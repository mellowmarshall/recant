#![doc = "Shared canonical RFC 8259 JSON primitives for R-MIR reports and audit certificates."]

use crate::interp::Site;
use std::fmt::Write;

#[doc = "Append a properly escaped RFC 8259 JSON string literal."]
pub(crate) fn push_str(out: &mut String, s: &str) {
    out.push('"');
    let mut start = 0;
    for (i, byte) in s.bytes().enumerate() {
        let esc = match byte {
            b'"' => "\\\"",
            b'\\' => "\\\\",
            0x08 => "\\b",
            0x0c => "\\f",
            b'\n' => "\\n",
            b'\r' => "\\r",
            b'\t' => "\\t",
            b'<' => "\\u003c",
            b'>' => "\\u003e",
            b'&' => "\\u0026",
            0..=0x1f => {
                out.push_str(&s[start..i]);
                let _ = write!(out, "\\u{byte:04x}");
                start = i + 1;
                continue;
            }
            _ => continue,
        };
        out.push_str(&s[start..i]);
        out.push_str(esc);
        start = i + 1;
    }
    out.push_str(&s[start..]);
    out.push('"');
}

#[doc = "Append an optional JSON string or `null`."]
pub(crate) fn push_opt_str(out: &mut String, s: Option<&str>) {
    match s {
        Some(v) => push_str(out, v),
        None => out.push_str("null"),
    }
}

#[doc = "Append an optional `usize` or `null`."]
pub(crate) fn push_opt_usize(out: &mut String, v: Option<usize>) {
    match v {
        Some(n) => {
            let _ = write!(out, "{n}");
        }
        None => out.push_str("null"),
    }
}

#[doc = "Append an optional `u64` or `null`."]
pub(crate) fn push_opt_u64(out: &mut String, v: Option<u64>) {
    match v {
        Some(n) => {
            let _ = write!(out, "{n}");
        }
        None => out.push_str("null"),
    }
}

#[doc = "Append an optional `bool` or `null`."]
pub(crate) fn push_opt_bool(out: &mut String, v: Option<bool>) {
    match v {
        Some(b) => out.push_str(if b { "true" } else { "false" }),
        None => out.push_str("null"),
    }
}

#[doc = "Append a finite `f64` as a canonical RFC 8259 JSON number, or `null` when non-finite."]
pub(crate) fn push_f64(out: &mut String, v: f64) {
    if !v.is_finite() {
        out.push_str("null");
        return;
    }
    let normalized = if v == 0.0 { 0.0 } else { v };
    let _ = write!(out, "{normalized}");
}

#[doc = "Append an optional `f64`, mapping `None` and non-finite floats to `null`."]
pub(crate) fn push_opt_f64(out: &mut String, v: Option<f64>) {
    match v {
        Some(n) => push_f64(out, n),
        None => out.push_str("null"),
    }
}

#[doc = "Append a slice of `u32` words as a JSON integer array."]
pub(crate) fn push_u32_slice(out: &mut String, xs: &[u32]) {
    out.push('[');
    for (i, x) in xs.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let _ = write!(out, "{x}");
    }
    out.push(']');
}

#[doc = "Append an R-MIR `Site` object with `kind`, `block`, and `instr_index`."]
pub(crate) fn push_site(out: &mut String, site: Site) {
    match site {
        Site::Instr(block, idx) => {
            let _ = write!(
                out,
                "{{\"kind\":\"instr\",\"block\":{block},\"instr_index\":{idx}}}"
            );
        }
        Site::Head(block) => {
            let _ = write!(
                out,
                "{{\"kind\":\"head\",\"block\":{block},\"instr_index\":null}}"
            );
        }
        Site::Tail(block) => {
            let _ = write!(
                out,
                "{{\"kind\":\"tail\",\"block\":{block},\"instr_index\":null}}"
            );
        }
    }
}

#[doc = "Format an R-MIR `Site` cleanly for Markdown tables."]
pub(crate) fn site_label(site: Site) -> String {
    match site {
        Site::Instr(block, idx) => format!("b{block}:i{idx}"),
        Site::Head(block) => format!("b{block}:head"),
        Site::Tail(block) => format!("b{block}:tail"),
    }
}

#[doc = "Escape Markdown table cell delimiters and newlines cleanly."]
pub(crate) fn md_cell(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '|' | '\\' | '`' => {
                out.push('\\');
                out.push(ch);
            }
            '\n' | '\r' => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_string_escaping_and_non_finite_floats() {
        let mut s = String::new();
        push_str(&mut s, "a\"b\\c\n\r\t\x08\x0c\x01<&>");
        assert_eq!(
            s,
            "\"a\\\"b\\\\c\\n\\r\\t\\b\\f\\u0001\\u003c\\u0026\\u003e\""
        );

        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let mut out = String::new();
            push_f64(&mut out, bad);
            assert_eq!(out, "null");
        }
        let mut neg_zero = String::new();
        push_f64(&mut neg_zero, -0.0);
        assert_eq!(neg_zero, "0");
    }
}
