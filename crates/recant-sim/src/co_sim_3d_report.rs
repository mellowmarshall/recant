//! Fixed-order signoff tables for the coupled clock, link and thermal model.

use crate::co_sim_3d::{CoSimError, CoSimPoint, sweep_3d_cosim};
use crate::report::{Format, json_text, markdown_text};

/// Scope and calibration status of the entire report.
pub const PROVENANCE: &str = "[I] UNCALIBRATED analytical 3D electro-thermal-optical estimates";
/// Version of the ordered signoff tables.
pub const SCHEMA_VERSION: &str = "1.0.0";

/// Two views of the same stable operating points.
#[derive(Clone, Debug, PartialEq)]
pub struct CoSim3dReport {
    /// Free text escaped for the output format.
    pub title: String,
    /// Shared table rows in sweep order.
    pub points: Vec<CoSimPoint>,
}

/// Evaluate the standard sweep once. A failed point aborts the report.
pub fn co_sim_3d_report(title: &str) -> Result<CoSim3dReport, CoSimError> {
    Ok(CoSim3dReport {
        title: title.to_owned(),
        points: sweep_3d_cosim()?,
    })
}

impl CoSim3dReport {
    /// RFC 8259 JSON with round-trip numbers and null for absent or
    /// non-finite fields in caller-edited results.
    pub fn to_json(&self) -> String {
        let mut out = format!(
            r#"{{"schema_version":"{SCHEMA_VERSION}","provenance":"{PROVENANCE}","title":{}"#,
            json_text(&self.title)
        );
        self.tables(Format::Json, &mut out);
        out.push_str("}\n");
        out
    }

    /// Render the same rows with a single-line, escaped title.
    pub fn to_markdown(&self) -> String {
        let mut out = format!(
            "# {}\n\n{PROVENANCE} · schema {SCHEMA_VERSION}\n\nThe fraction m moves capacitance from tap one to tap zero. The stack and Ohmic recovery fractions multiply. Floquet attenuation also includes reflected power. The tier skew budget is 2°. A negative optical margin misses the target BER.\n",
            markdown_text(&self.title)
        );
        self.tables(Format::Markdown, &mut out);
        out
    }

    fn tables(&self, fmt: Format, out: &mut String) {
        fmt.table(
            out,
            "equilibria",
            "Junction power and stability",
            self.points.iter().map(|p| {
                let c = p.config;
                [
                    ("tiers", "Tiers", Some(f64::from(c.tiers))),
                    ("rtwo_imbalance", "m", Some(c.rtwo_imbalance)),
                    ("ambient_k", "Ambient (K)", Some(c.ambient_k)),
                    ("r_th_k_per_w", "Rth (K/W)", Some(c.r_th_k_per_w)),
                    ("junction_k", "Junction (K)", Some(p.junction_k)),
                    ("p_adiab_w", "Clock (W)", Some(p.p_adiab_w)),
                    ("p_leak_w", "Leakage (W)", Some(p.p_leak_w)),
                    (
                        "p_heater_total_w",
                        "Heaters (W)",
                        Some(p.wdm.mrr.p_heater_total_w),
                    ),
                    ("p_wdm_w", "WDM incl. heaters (W)", Some(p.p_wdm_w)),
                    ("p_total_w", "Total (W)", Some(p.p_total_w)),
                    ("loop_gain", "Gain", Some(p.loop_gain)),
                    ("residual_k", "Residual (K)", Some(p.residual_k)),
                    ("iterations", "Iterations", Some(p.iterations as f64)),
                ]
            }),
        );
        fmt.table(
            out,
            "delivery",
            "Clock recovery and optical margin",
            self.points.iter().map(|p| {
                let c = p.config;
                let ring = &p.ring;
                [
                    ("tiers", "Tiers", Some(f64::from(c.tiers))),
                    ("rtwo_imbalance", "m", Some(c.rtwo_imbalance)),
                    ("ambient_k", "Ambient (K)", Some(c.ambient_k)),
                    ("r_th_k_per_w", "Rth (K/W)", Some(c.r_th_k_per_w)),
                    ("f_osc_hz", "Clock (Hz)", Some(ring.f_osc_hz)),
                    (
                        "max_tier_skew_deg",
                        "Tier skew (°)",
                        Some(p.stack.max_tier_skew_deg),
                    ),
                    (
                        "rotation_invariant_skew_deg",
                        "Ring skew (°)",
                        Some(ring.rotation_invariant_skew_deg),
                    ),
                    (
                        "rotation_invariant_skew_ps",
                        "Ring skew (ps)",
                        Some(ring.rotation_invariant_skew_ps),
                    ),
                    ("q_ring", "Floquet Q", ring.q_ring),
                    ("q_ohmic", "Ohmic Q", ring.q_ohmic),
                    (
                        "bragg_attenuation_half",
                        "Bragg estimate (Np)",
                        Some(ring.bragg_attenuation_half),
                    ),
                    ("eta_3d", "Stack η", Some(p.stack.eta_3d)),
                    ("eta_ohmic", "Ohmic η", Some(ring.eta_ohmic)),
                    ("eta_eff", "Combined η", Some(p.eta_eff)),
                    (
                        "link_margin_db",
                        "Margin (dB)",
                        Some(p.wdm.receiver.link_margin_db),
                    ),
                ]
            }),
        );
    }
}
