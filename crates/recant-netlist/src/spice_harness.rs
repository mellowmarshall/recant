//! Standalone ngspice transient decks with ideal power clocks and
//! complementary stimuli. Switches and lumped loads are behavioral models.
//! The resulting charge and energy probes are [I] UNCALIBRATED.

use std::fmt::Write;

use crate::adiabatic::{AdiabaticCellKind as Cell, AdiabaticFamily, AdiabaticNetlist};
use crate::adiabatic_emit::{sanitize_spice_ident, spice_subcircuit};
use crate::adiabatic_verify;
use crate::timing::power_clocks;

/// Transient controls in SI units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpiceHarnessConfig {
    /// Peak power-clock voltage.
    pub vdd_v: f64,
    /// Full power-clock periods per second.
    pub freq_hz: f64,
    /// Positive number of complete periods.
    pub cycles: u32,
    /// Transient output interval and maximum time step in seconds.
    pub t_step_s: f64,
}

impl SpiceHarnessConfig {
    /// Check input and derived source amplitudes, periods, step and stop time.
    pub fn validate(&self) -> Result<(), String> {
        let period = self.freq_hz.recip();
        let max_step = period / 8.0;
        for (name, value) in [
            ("vdd_v", self.vdd_v),
            ("freq_hz", self.freq_hz),
            ("cycles", f64::from(self.cycles)),
            ("t_step_s", self.t_step_s),
            ("clock amplitude", self.vdd_v / 2.0),
            ("stimulus period", 2.0 * period),
            ("stimulus rise time", period / 4.0),
            ("maximum time step", max_step),
            ("stop time", f64::from(self.cycles) * period),
        ] {
            if !value.is_finite() || value <= 0.0 {
                return Err(format!("{name} must be finite and positive"));
            }
        }
        if self.t_step_s > max_step {
            return Err("t_step_s must be at most one eighth of the clock period".into());
        }
        Ok(())
    }
}

/// Differential inputs select which output rail tracks the power clock.
/// The opposite rail discharges to ground. Each load models 1 fF per FET
/// divided among the cell's output rails.
pub(crate) fn cell_model(
    out: &mut String,
    family: AdiabaticFamily,
    kind: Cell,
    hold_vdd: Option<f64>,
) {
    let name = kind.spice_cell_name(family);
    let _ = write!(out, ".subckt {name}");
    for a in ["a", "b", "c"].iter().take(kind.input_arity()) {
        let _ = write!(out, " {a} {a}b");
    }
    for i in 0..kind.output_arity() {
        let _ = write!(out, " q{i} qb{i}");
    }
    out.push_str(" clk vdd vss\n");
    let logic: &[&str] = match kind {
        Cell::Buffer => &["V(a,ab)>0"],
        Cell::Inv => {
            out.push_str("Vt q0 ab 0\nVf qb0 a 0\n");
            &[]
        }
        Cell::AndOr => &["(V(a,ab)>0) && (V(b,bb)>0)"],
        Cell::NandNor => &["(V(a,ab)<0) || (V(b,bb)<0)"],
        Cell::XorXnor => &["(V(a,ab)>0) != (V(b,bb)>0)"],
        Cell::Mux2 => &["(V(a,ab)>0) ? (V(b,bb)>0) : (V(c,cb)>0)"],
        Cell::Fredkin => &[
            "V(a,ab)>0",
            "(V(a,ab)>0) ? (V(c,cb)>0) : (V(b,bb)>0)",
            "(V(a,ab)>0) ? (V(b,bb)>0) : (V(c,cb)>0)",
        ],
    };
    let cap = kind.transistor_count(family) as f64 * 1e-15 / (2 * kind.output_arity()) as f64;
    for (i, expr) in logic.iter().enumerate() {
        let _ = write!(out, "Bsel{i} sel{i} vss V=");
        if let Some(peak) = hold_vdd {
            let _ = writeln!(out, "V(vdd,clk)/{peak:e}*(({expr}) ? 1 : -1)");
        } else {
            let _ = writeln!(out, "({expr}) ? 1 : -1");
        }
        let _ = writeln!(out, "St{i} clk q{i} sel{i} vss pass_gate");
        let _ = writeln!(out, "Sf{i} clk qb{i} vss sel{i} pass_gate");
        let _ = writeln!(out, "Sdt{i} q{i} vss vss sel{i} pass_gate");
        let _ = writeln!(out, "Sdf{i} qb{i} vss sel{i} vss pass_gate");
        let _ = writeln!(out, "Ct{i} q{i} vss {cap:e}\nCf{i} qb{i} vss {cap:e}");
    }
    let _ = writeln!(out, ".ends {name}");
}

pub(crate) fn stimulus(out: &mut String, net: &AdiabaticNetlist, cfg: SpiceHarnessConfig) {
    let period = cfg.freq_hz.recip();
    let rise = period / 4.0;
    let high = period - rise;
    let repeat = 2.0 * period;
    let vdd = cfg.vdd_v;
    let mut zero = vec![false; net.vars.len()];
    for &v in &net.zero_vars {
        zero[v] = true;
    }
    for i in 0..net.inputs.len() {
        for (rail, from, to) in [("t", 0.0, vdd), ("f", vdd, 0.0)] {
            let _ = write!(out, "Vin_{i}_{rail} in_{i}_{rail} 0 ");
            if zero[i / net.width] {
                let _ = writeln!(out, "DC {from:e}");
            } else {
                let delay = (i % 4) as f64 * rise;
                let _ = writeln!(
                    out,
                    "PULSE({from:e} {to:e} {delay:e} {rise:e} {rise:e} {high:e} {repeat:e})"
                );
            }
        }
    }
}

/// Emit a complete deterministic verification deck for a checked pipeline.
/// The clock sequence starts on ph1 at stage zero and lags by one phase per
/// stage. Signed integrals use positive charge and energy for power delivered
/// by each source.
pub fn emit_adiabatic_spice_harness(
    net: &AdiabaticNetlist,
    cfg: SpiceHarnessConfig,
) -> Result<String, String> {
    cfg.validate()?;
    adiabatic_verify::verify(net).map_err(|e| e.to_string())?;
    let clocks = power_clocks(net.family);
    let mut name = sanitize_spice_ident(&net.name);
    let mut out =
        String::from("* Recant transient verification [I] UNCALIBRATED switch and load model\n");
    out.push_str(".model pass_gate SW(Ron=100 Roff=1e12 Vt=0 Vh=0.1)\n");
    let mut kinds = Vec::new();
    for cell in net.stages.iter().flat_map(|s| &s.cells) {
        if !kinds.contains(&cell.kind) {
            kinds.push(cell.kind);
            if name.eq_ignore_ascii_case(cell.kind.spice_cell_name(net.family)) {
                name.insert_str(0, "dut_");
            }
            cell_model(&mut out, net.family, cell.kind, None);
        }
    }
    out.push_str(&spice_subcircuit(net, &name, clocks));
    let _ = writeln!(out, "Vdd vdd 0 DC {:e}", cfg.vdd_v);
    let half = cfg.vdd_v / 2.0;
    for (i, phase) in clocks.iter().enumerate() {
        let angle = -(i as i32 * 360 / clocks.len() as i32);
        let _ = writeln!(
            out,
            "V{phase} {phase} 0 SIN({half:e} {half:e} {:e} 0 0 {angle})",
            cfg.freq_hz
        );
    }
    stimulus(&mut out, net, cfg);
    let _ = write!(out, "Xdut {} vdd 0", clocks.join(" "));
    for (prefix, wires) in [("in", &net.inputs), ("out", &net.outputs)] {
        for i in 0..wires.len() {
            let _ = write!(out, " {prefix}_{i}_t {prefix}_{i}_f");
        }
    }
    let _ = writeln!(out, " {name}");
    let stop = f64::from(cfg.cycles) * cfg.freq_hz.recip();
    let step = cfg.t_step_s;
    let _ = writeln!(out, ".TRAN {step:e} {stop:e} 0 {step:e}");
    for phase in clocks {
        let _ = writeln!(
            out,
            ".MEASURE TRAN charge_{phase} INTEG PAR('-I(V{phase})') FROM=0 TO={stop:e}"
        );
        let _ = writeln!(
            out,
            ".MEASURE TRAN energy_{phase} INTEG PAR('-V({phase})*I(V{phase})') FROM=0 TO={stop:e}"
        );
    }
    out.push_str(".END\n");
    Ok(out)
}
