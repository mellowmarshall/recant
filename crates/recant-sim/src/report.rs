//! Deterministic numeric tables with format-specific caption escaping.

use std::fmt::Write;

pub(crate) fn json_text(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\0'..='\x1f' => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}

pub(crate) fn markdown_text(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}') {
            let _ = write!(out, "\\u{{{:x}}}", c as u32);
        } else if c.is_ascii_punctuation() {
            let _ = write!(out, "&#{};", c as u32);
        } else {
            out.push(c);
        }
    }
    out
}

#[derive(Clone, Copy)]
pub(crate) enum Format {
    Json,
    Markdown,
}

type Field = (&'static str, &'static str, Option<f64>);

impl Format {
    pub(crate) fn table<const N: usize>(
        self,
        out: &mut String,
        key: &str,
        heading: &str,
        rows: impl Iterator<Item = [Field; N]>,
    ) {
        match self {
            Self::Json => {
                let _ = write!(out, ",\"{key}\":[");
            }
            Self::Markdown => {
                let _ = writeln!(out, "\n## {heading}\n");
            }
        }
        for (index, row) in rows.enumerate() {
            match self {
                Self::Json => {
                    if index > 0 {
                        out.push(',');
                    }
                    out.push('{');
                }
                Self::Markdown => {
                    if index == 0 {
                        out.push('|');
                        for (_, label, _) in row {
                            let _ = write!(out, " {label} |");
                        }
                        let _ = writeln!(out, "\n|{}", "---:|".repeat(N));
                    }
                    out.push('|');
                }
            }
            for (j, (name, _, value)) in row.into_iter().enumerate() {
                let finite = value.filter(|v| v.is_finite());
                match self {
                    Self::Json => {
                        if j > 0 {
                            out.push(',');
                        }
                        let _ = write!(out, "\"{name}\":");
                        if let Some(v) = finite {
                            let _ = write!(out, "{v:?}");
                        } else {
                            out.push_str("null");
                        }
                    }
                    Self::Markdown => match finite {
                        None => out.push_str(" — |"),
                        Some(v) if v.fract() == 0.0 && v.abs() < 1e5 => {
                            let v = if v == 0.0 { 0.0 } else { v };
                            let _ = write!(out, " {v:.0} |");
                        }
                        Some(v) if (1e-3..1e5).contains(&v.abs()) => {
                            let _ = write!(out, " {v:.6} |");
                        }
                        Some(v) => {
                            let _ = write!(out, " {v:.6e} |");
                        }
                    },
                }
            }
            out.push(match self {
                Self::Json => '}',
                Self::Markdown => '\n',
            });
        }
        if matches!(self, Self::Json) {
            out.push(']');
        }
    }
}
