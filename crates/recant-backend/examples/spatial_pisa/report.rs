use recant_mir::spatial::cost::CostReport;
use std::fmt::Write;

pub fn json_string(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\0'..='\x1f' => write!(out, "\\u{:04x}", u32::from(c)).unwrap(),
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}

pub fn markdown_cell(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '|' | '\\' | '`' | '[' | ']' | '_' | '*' | '~' => {
                out.push('\\');
                out.push(c);
            }
            c if c.is_control() => out.push(' '),
            _ => out.push(c),
        }
    }
    out
}

pub fn checked_energy(cost: &CostReport) -> Result<f64, &'static str> {
    let values = cost
        .links
        .iter()
        .flat_map(|link| [link.pj_per_word, link.bandwidth_gbps, link.total_pj]);
    if !values.chain([cost.total_pj]).all(f64::is_finite) {
        return Err("non-finite spatial link cost");
    }
    Ok(if cost.total_pj == 0.0 {
        0.0
    } else {
        cost.total_pj
    })
}
