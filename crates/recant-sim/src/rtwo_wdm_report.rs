//! Fixed-order RFC 8259 and Markdown views of the same RTWO and WDM sweeps.

use crate::rtwo_ring::{RtwoPoint, sweep_rtwo_imbalance};
use crate::wdm_link::{WdmPoint, sweep_wdm_link};
use std::fmt::Write;

/// Model boundary for every reported quantity.
pub const PROVENANCE: &str = "[I] UNCALIBRATED analytical RTWO and Kerr microcomb WDM estimates";
/// Version of the four ordered tables.
pub const SCHEMA_VERSION: &str = "1.0.0";

/// One reproducible set of sweeps, with an optional caller-supplied caption.
#[derive(Clone, Debug, PartialEq)]
pub struct RtwoWdmReport {
    /// Free text, escaped independently in each format.
    pub title: String,
    /// Six imbalance points in increasing order.
    pub rtwo: Vec<RtwoPoint>,
    /// Channel, distance and temperature grid.
    pub wdm: Vec<WdmPoint>,
}

/// Evaluate the eight-phase RTWO and 48 WDM operating points.
pub fn rtwo_wdm_report(title: &str) -> Result<RtwoWdmReport, &'static str> {
    Ok(RtwoWdmReport {
        title: title.to_owned(),
        rtwo: sweep_rtwo_imbalance()?,
        wdm: sweep_wdm_link()?,
    })
}

fn json_text(text: &str) -> String {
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

fn markdown_text(text: &str) -> String {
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
enum Format {
    Json,
    Markdown,
}

type Field = (&'static str, &'static str, Option<f64>);

impl Format {
    fn table<const N: usize>(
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

impl RtwoWdmReport {
    /// Round-trip finite numbers. Absent crossings, unbounded Q or non-finite
    /// values in edited reports become null.
    pub fn to_json(&self) -> String {
        let mut out = format!(
            r#"{{"schema_version":"{SCHEMA_VERSION}","provenance":"{PROVENANCE}","title":{}"#,
            json_text(&self.title)
        );
        self.tables(Format::Json, &mut out);
        out.push_str("}\n");
        out
    }

    /// Human-readable summary, with missing or non-finite entries marked by a dash.
    pub fn to_markdown(&self) -> String {
        let mut out = format!(
            "# {}\n\n{PROVENANCE} · schema {SCHEMA_VERSION}\n\nFixed-pump equality is an energy comparison. A negative margin misses the target BER. The last two lengths use the minimum pump for that BER.\n",
            markdown_text(&self.title)
        );
        self.tables(Format::Markdown, &mut out);
        out
    }

    fn tables(&self, fmt: Format, out: &mut String) {
        fmt.table(
            out,
            "rtwo",
            "RTWO load imbalance",
            self.rtwo.iter().map(|p| {
                let m = &p.metrics;
                [
                    ("imbalance", "m", Some(p.imbalance)),
                    ("f_osc_hz", "Frequency (Hz)", Some(m.f_osc_hz)),
                    ("nominal_f_hz", "Uniform (Hz)", Some(m.nominal_f_hz)),
                    ("freq_pull_frac", "Pull", Some(m.freq_pull_frac)),
                    ("max_phase_skew_deg", "Skew (°)", Some(m.max_phase_skew_deg)),
                    (
                        "max_timing_skew_ps",
                        "Skew (ps)",
                        Some(m.max_timing_skew_ps),
                    ),
                    (
                        "amplitude_ripple_frac",
                        "Ripple",
                        Some(m.amplitude_ripple_frac),
                    ),
                    ("alpha_half", "Loss (Np)", Some(m.alpha_half)),
                    ("q_ring", "Q", m.q_ring),
                    ("eta_rtwo", "Recovery", Some(m.eta_rtwo)),
                ]
            }),
        );
        fmt.table(
            out,
            "taps",
            "RTWO phases relative to tap zero",
            self.rtwo.iter().flat_map(|p| {
                p.metrics.taps.iter().enumerate().map(move |(k, t)| {
                    [
                        ("imbalance", "m", Some(p.imbalance)),
                        ("tap", "Tap", Some(k as f64)),
                        ("passive_magnitude", "Passive", Some(t.passive_magnitude)),
                        ("magnitude", "Sustained", Some(t.magnitude)),
                        ("phase_deg", "Phase (°)", Some(t.phase_deg)),
                        ("phase_error_deg", "Error (°)", Some(t.phase_error_deg)),
                        ("timing_skew_s", "Skew (s)", Some(t.timing_skew_s)),
                    ]
                })
            }),
        );
        fmt.table(
            out,
            "wdm",
            "Kerr comb and microring receiver",
            self.wdm.iter().map(|p| {
                let m = &p.metrics;
                let r = m.receiver;
                [
                    (
                        "num_channels",
                        "Channels",
                        Some(p.config.num_channels as f64),
                    ),
                    ("length_mm", "Length (mm)", Some(p.config.length_mm)),
                    ("delta_t_k", "ΔT (K)", Some(p.config.delta_t_k)),
                    ("agg_bw_gbps", "Gbit/s", Some(m.agg_bw_gbps)),
                    ("xtalk_frac", "Crosstalk", Some(m.mrr.xtalk_frac)),
                    (
                        "p_heater_total_w",
                        "Heaters (W)",
                        Some(m.mrr.p_heater_total_w),
                    ),
                    ("p_tx_ch_w", "Launch (W)", Some(m.p_tx_ch_w)),
                    ("loss_db", "Loss (dB)", Some(m.loss_db)),
                    ("p_rx_avg_w", "Received (W)", Some(m.p_rx_avg_w)),
                    ("p_rx_req_w", "Required (W)", Some(r.p_rx_req_w)),
                    ("q_factor", "Q", Some(r.q_factor)),
                    ("snr_db", "SNR (dB)", Some(r.snr_db)),
                    ("ber", "BER", Some(r.ber)),
                    ("target_ber", "Target BER", Some(p.config.target_ber)),
                    ("link_margin_db", "Margin (dB)", Some(r.link_margin_db)),
                ]
            }),
        );
        fmt.table(
            out,
            "energy",
            "Optical and copper energy per bit",
            self.wdm.iter().map(|p| {
                let e = &p.metrics.energy;
                [
                    (
                        "num_channels",
                        "Channels",
                        Some(p.config.num_channels as f64),
                    ),
                    ("length_mm", "Length (mm)", Some(p.config.length_mm)),
                    ("delta_t_k", "ΔT (K)", Some(p.config.delta_t_k)),
                    ("e_laser_j_per_bit", "Laser (J)", Some(e.e_laser_j_per_bit)),
                    (
                        "e_heater_j_per_bit",
                        "Heaters (J)",
                        Some(e.e_heater_j_per_bit),
                    ),
                    ("e_mod_j_per_bit", "Modulator (J)", Some(e.e_mod_j_per_bit)),
                    ("e_rx_j_per_bit", "RX (J)", Some(e.e_rx_j_per_bit)),
                    ("e_total_j_per_bit", "Fixed (J)", Some(e.e_total_j_per_bit)),
                    ("e_word_32b_j", "32 bits (J)", Some(e.e_word_32b_j)),
                    ("e_elec_j_per_bit", "Copper (J)", Some(e.e_elec_j_per_bit)),
                    ("crossover_length_mm", "Fixed (mm)", e.crossover_length_mm),
                    (
                        "e_min_pump_j_per_bit",
                        "Minimum pump (J)",
                        Some(e.e_min_pump_j_per_bit),
                    ),
                    (
                        "min_pump_first_mm",
                        "First (mm)",
                        e.min_pump_crossovers_mm.first().copied(),
                    ),
                    (
                        "min_pump_second_mm",
                        "Second (mm)",
                        e.min_pump_crossovers_mm.get(1).copied(),
                    ),
                ]
            }),
        );
    }
}
