use super::{CASES, PROVENANCE, Report, SAMPLES, Timing, WARMUP};
use std::fmt::Write;
use std::{format, string::String};

fn quote(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\0'..='\u{1f}' => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}

fn cell(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('|', "&#124;")
        .replace('`', "&#96;")
        .replace(['\r', '\n'], " ")
}

fn number(value: f64) -> String {
    if value.is_finite() {
        format!("{value}")
    } else {
        String::from("null")
    }
}

fn timing(t: Timing) -> String {
    format!(
        r#"{{"recant_ns_per_op":{},"reference_ns_per_op":{},"slowdown_ratio":{}}}"#,
        number(t.recant_ns_per_op),
        number(t.reference_ns_per_op),
        number(t.slowdown_ratio())
    )
}

impl Report {
    /// Strict RFC 8259 JSON in suite order. Non-finite measurements render as null.
    pub fn to_json(&self) -> String {
        let mut out = format!(
            r#"{{"provenance":"{PROVENANCE}","compiler":{},"arch":{},"flags":"-O3 -std=c99","clock":"CLOCK_MONOTONIC","statistic":"median","samples":{SAMPLES},"warmup":{WARMUP},"iterations":{},"parity_cases":{CASES},"measurements":["#,
            quote(&self.compiler),
            quote(self.arch),
            self.iterations
        );
        for (i, m) in self.measurements.iter().enumerate() {
            if i != 0 {
                out.push(',');
            }
            let _ = write!(
                out,
                r#"{{"kernel":{},"forward":{},"backward":{}}}"#,
                quote(m.kernel),
                timing(m.forward),
                timing(m.backward)
            );
        }
        out.push_str("]}");
        out
    }

    /// A Markdown table with the same samples and ratios as the JSON report.
    pub fn to_markdown(&self) -> String {
        let mut out = format!(
            "# Native C99 benchmark\n\n{} on {} with `-O3 -std=c99`\n\n\
             `{PROVENANCE}` uses CLOCK_MONOTONIC. Times are medians of {SAMPLES} samples \
             of {} calls after {WARMUP} warmup calls. Each kernel passed {CASES} forward and inverse checks. \
             Ratios divide Recant time by handwritten C time (1.0x). This benchmark does not measure hardware energy.\n\n\
             | Kernel | Forward Recant ns/op | Forward C ns/op | Ratio | Backward Recant ns/op | Backward C ns/op | Ratio |\n\
             |---|---:|---:|---:|---:|---:|---:|\n",
            cell(&self.compiler),
            cell(self.arch),
            self.iterations
        );
        for m in &self.measurements {
            let _ = write!(out, "| {} |", cell(m.kernel));
            for t in [m.forward, m.backward] {
                let _ = write!(
                    out,
                    " {:.3} | {:.3} | {:.3}x |",
                    t.recant_ns_per_op,
                    t.reference_ns_per_op,
                    t.slowdown_ratio()
                );
            }
            out.push('\n');
        }
        out
    }
}
