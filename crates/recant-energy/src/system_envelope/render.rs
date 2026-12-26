use std::fmt::Write;

use super::{FrequencyEnvelope, SystemPoint, Thresholds, TrafficLimit};

/// RFC 8259 number with round-trip precision. Guard even a manually edited report.
pub fn json_number(value: f64) -> String {
    if value.is_finite() {
        format!("{value:e}")
    } else {
        "null".into()
    }
}

/// Encode a complete JSON string, including quotes.
pub fn json_string(value: &str) -> String {
    let mut out = String::from("\"");
    for ch in value.chars() {
        match ch {
            '"' | '\\' => {
                out.push('\\');
                out.push(ch);
            }
            c if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}') => {
                write!(out, "\\u{:04x}", c as u32).unwrap();
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Encode untrusted labels without permitting extra cells, lines, code spans or HTML.
pub fn markdown_cell(value: &str) -> String {
    let mut out = String::new();
    for ch in value.chars() {
        match ch {
            c if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}') => {
                write!(out, "\\u{:04x}", c as u32).unwrap();
            }
            '|' | '`' | '\\' | '<' | '>' | '&' => write!(out, "&#{};", ch as u32).unwrap(),
            c => out.push(c),
        }
    }
    out
}

impl SystemPoint {
    /// Canonical component ledger in SI units.
    pub fn to_json(&self) -> String {
        let mut s = format!(
            "{{\"arch\":{},\"calibrated\":false,\"provenance_tag\":{}",
            json_string(self.arch.key()),
            json_string(self.provenance_tag())
        );
        for (name, n) in [
            ("freq_hz", self.freq_hz),
            ("cycles_per_op", self.cycles_per_op),
            ("compute_j", self.compute_j),
            ("retention_j", self.retention_j),
            ("wake_park_j", self.wake_park_j),
            ("rtwo_j", self.rtwo_j),
            ("link_j", self.link_j),
            ("optical_compute_j", self.optical_compute_j),
            ("energy_per_op_j", self.energy_per_op_j),
            ("edp_per_op_js", self.edp_per_op_js),
        ] {
            write!(s, ",\"{name}\":{}", json_number(n)).unwrap();
        }
        s.push('}');
        s
    }
}

impl FrequencyEnvelope {
    /// All frequency intervals and the complete winning operating points.
    pub fn to_json(&self) -> String {
        let windows = self
            .windows
            .iter()
            .map(|w| {
                format!(
                    "{{\"f_min_hz\":{},\"f_max_hz\":{}}}",
                    json_number(w.f_min_hz),
                    json_number(w.f_max_hz)
                )
            })
            .collect::<Vec<_>>()
            .join(",");
        format!(
            "{{\"min_energy\":{},\"min_edp\":{},\"windows\":[{windows}]}}",
            self.min_energy.to_json(),
            self.min_edp.to_json()
        )
    }
}

impl TrafficLimit {
    fn to_json(self) -> String {
        match self {
            Self::Never => "null".into(),
            Self::Unbounded => json_string("unbounded"),
            Self::At(n) => json_number(n),
        }
    }
}

impl Thresholds {
    /// Thresholds with null for infeasible comparisons.
    pub fn to_json(&self) -> String {
        let opt = |v: Option<f64>| v.map_or_else(|| "null".into(), json_number);
        format!(
            concat!(
                "{{\"freq_hz\":{},\"serdes_max_link_bits_per_op\":{},",
                "\"wdm_max_link_bits_per_op\":{},\"min_wpe_vs_monolithic\":{},",
                "\"min_wpe_vs_cmos\":{},\"min_wpe\":{},\"min_park_duty\":{}}}"
            ),
            json_number(self.freq_hz),
            self.serdes_max_link_bits_per_op.to_json(),
            self.wdm_max_link_bits_per_op.to_json(),
            opt(self.min_wpe_vs_monolithic),
            opt(self.min_wpe_vs_cmos),
            opt(self.min_wpe),
            opt(self.min_park_duty)
        )
    }
}
