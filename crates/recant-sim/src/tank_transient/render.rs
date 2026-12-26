//! Fixed-order RFC 8259 and Markdown views of the same burst.

use std::fmt::Write;

use super::{PROVENANCE, TANK_TRANSIENT_SCHEMA_VERSION, TankMetrics, TankTransientReport};

fn number(v: f64) -> String {
    if v.is_finite() {
        format!("{v:?}")
    } else {
        "null".into()
    }
}

fn quoted(s: &str) -> String {
    let mut out = String::from("\"");
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\0'..='\x1f' => {
                let _ = write!(out, "\\u{:04x}", ch as u32);
            }
            _ => out.push(ch),
        }
    }
    out.push('"');
    out
}

impl TankMetrics {
    fn json(&self) -> String {
        format!(
            concat!(
                r#"{{"provenance":{},"stored_start_j":{},"stored_end_j":{},"drive_input_j":{},"#,
                r#""esr_loss_j":{},"load_dissipation_j":{},"energy_balance_rel_err":{},"#,
                r#""peak_voltage_droop_v":{},"effective_eta":{},"unloaded_q":{},"loaded_q":{},"#,
                r#""max_phase_skew_s":{},"jitter_margin_ok":{}}}"#
            ),
            quoted(PROVENANCE),
            number(self.stored_start_j),
            number(self.stored_end_j),
            number(self.drive_input_j),
            number(self.esr_loss_j),
            number(self.load_dissipation_j),
            number(self.energy_balance_rel_err),
            number(self.peak_voltage_droop_v),
            number(self.effective_eta),
            number(self.unloaded_q),
            number(self.loaded_q),
            number(self.max_phase_skew_s),
            self.jitter_margin_ok,
        )
    }

    fn row(&self, out: &mut String) {
        for v in [
            self.stored_start_j,
            self.stored_end_j,
            self.drive_input_j,
            self.esr_loss_j,
            self.load_dissipation_j,
            self.energy_balance_rel_err,
            self.peak_voltage_droop_v,
            self.effective_eta,
            self.unloaded_q,
            self.loaded_q,
            self.max_phase_skew_s,
        ] {
            let _ = write!(out, " {v:.6e} |");
        }
        let _ = writeln!(out, " {} |", self.jitter_margin_ok);
    }
}

impl TankTransientReport {
    /// All numbers round-trip. Non-finite fields in edited reports become null.
    pub fn to_json(&self) -> String {
        let c = self.config;
        let mut out = format!(
            concat!(
                r#"{{"schema_version":{},"provenance":{},"config":{{"family":{},"#,
                r#""l_h":{},"c_base_f":{},"r_esr_ohm":{},"drive_q":{},"vdd_v":{},"freq_hz":{},"#,
                r#""dt_s":{},"cycles":{},"load_modulation_frac":{},"jitter_rms_s":{},"seed":{}}},"#,
                r#""steps_per_cycle":{},"overall":{},"phases":["#
            ),
            quoted(TANK_TRANSIENT_SCHEMA_VERSION),
            quoted(PROVENANCE),
            quoted(&format!("{:?}", c.family)),
            number(c.l_h),
            number(c.c_base_f),
            number(c.r_esr_ohm),
            number(c.drive_q),
            number(c.vdd_v),
            number(c.freq_hz),
            number(c.dt_s),
            c.cycles,
            number(c.load_modulation_frac),
            number(c.jitter_rms_s),
            c.seed,
            self.steps_per_cycle,
            self.overall.json(),
        );
        for (k, phase) in self.phases.iter().enumerate() {
            if k != 0 {
                out.push(',');
            }
            let _ = write!(
                out,
                r#"{{"phase":{},"lag_s":{},"first_handoff_s":{},"metrics":{}}}"#,
                k,
                number(phase.lag_s),
                number(phase.first_handoff_s),
                phase.metrics.json()
            );
        }
        out.push_str("]}\n");
        out
    }

    /// Burst inputs, signed energy ledger and handoff margins in SI units.
    pub fn to_markdown(&self) -> String {
        let c = self.config;
        let mut out = format!(
            "# {:?} resonant transient\n\n{PROVENANCE} · schema {TANK_TRANSIENT_SCHEMA_VERSION}\n\n",
            c.family
        );
        let _ = writeln!(
            out,
            "{} cycles at {:e} Hz with {} steps per cycle. L = {:e} H, C₀ = {:e} F, ESR = {:e} Ω, drive Q = {:e}, Vdd = {:e} V. Load modulation = {}, RMS jitter = {:e} s, seed = {}.\n",
            c.cycles,
            c.freq_hz,
            self.steps_per_cycle,
            c.l_h,
            c.c_base_f,
            c.r_esr_ohm,
            c.drive_q,
            c.vdd_v,
            c.load_modulation_frac,
            c.jitter_rms_s,
            c.seed,
        );
        out.push_str("| Phase [I] UNCALIBRATED | Lag (s) | First handoff (s) | Start (J) | End (J) | Drive (J) | ESR (J) | Load (J) | Relative error | Droop (V) | η | Unloaded Q | Loaded Q | Skew (s) | Margin OK |\n");
        out.push_str(
            "|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|\n",
        );
        for (k, phase) in self.phases.iter().enumerate() {
            let _ = write!(
                out,
                "| {k} | {:.6e} | {:.6e} |",
                phase.lag_s, phase.first_handoff_s
            );
            phase.metrics.row(&mut out);
        }
        out.push_str("| Overall | — | — |");
        self.overall.row(&mut out);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_control_characters_and_delimiters() {
        assert_eq!(quoted("Ω\"\\\0\n\x1f"), r#""Ω\"\\\u0000\u000a\u001f""#);
    }
}
