//! Isolated overlapping trapezoids for 2LAL and S2LAL, sinusoidal RTWO taps.
//! [I] UNCALIBRATED switch hysteresis preserves the selected rail near the peak.
//! Forward switches have no reverse pass gate or hold latch during recovery.
//! Probes cover one full period after pipeline fill and one warm-up period.

mod validate;

pub use validate::validate_balanced_spice;

use crate::adiabatic_emit::spice_subcircuit;
use crate::balanced_signoff::BalancedPair;
use crate::physical_spec::Waveform;
use crate::spice_harness::{SpiceHarnessConfig, cell_model, stimulus};
use std::fmt::Write;

#[doc = "The example uses this minimum duration plus the pipeline fill time."]
pub const DEFAULT_TRANSIENT: SpiceHarnessConfig = SpiceHarnessConfig {
    vdd_v: 1.0,
    freq_hz: 1e6,
    cycles: 2,
    t_step_s: 1e-9,
};

impl BalancedPair<'_> {
    pub(crate) fn transient(
        &self,
        mut cfg: SpiceHarnessConfig,
    ) -> Result<SpiceHarnessConfig, String> {
        cfg.validate()?;
        let latency = self
            .baseline
            .terminal_stage()
            .max(self.balanced.terminal_stage());
        let cycles = u32::try_from(latency.div_ceil(self.phases) + 2)
            .map_err(|_| "pipeline exceeds the transient cycle range")?;
        cfg.cycles = cfg.cycles.max(cycles);
        cfg.validate()?;
        Ok(cfg)
    }
}

struct Timing {
    phases: usize,
    waveform: Waveform,
    cfg: SpiceHarnessConfig,
    slot: f64,
    start: f64,
    stop: f64,
}

impl Timing {
    fn new(pair: &BalancedPair<'_>, cfg: SpiceHarnessConfig) -> Result<Self, String> {
        let cfg = pair.transient(cfg)?;
        let period = cfg.freq_hz.recip();
        let slot = period / pair.phases as f64;
        let stop = period * f64::from(cfg.cycles);
        let start = period * f64::from(cfg.cycles - 1);
        if cfg.t_step_s > slot / 4.0 || start >= stop {
            return Err("time step must resolve the power-clock ramp".into());
        }
        Ok(Self {
            phases: pair.phases,
            waveform: pair.waveform,
            cfg,
            slot,
            start,
            stop,
        })
    }

    fn supply(&self, tag: &str, k: usize) -> String {
        let mut line = format!("Vphi_{tag}_{k} phi_{tag}_{k} 0 ");
        let vdd = self.cfg.vdd_v;
        if self.waveform == Waveform::SinusoidalResonant {
            let half = vdd / 2.0;
            let angle = -90 - (360 * k / self.phases) as i32;
            let _ = write!(
                line,
                "SIN({half:e} {half:e} {:e} 0 0 {angle})",
                self.cfg.freq_hz
            );
            return line;
        }
        line.push_str("PWL(");
        for i in 0..=self.phases {
            let offset = (i + self.phases - k) % self.phases;
            if i == 0 {
                line.push('0');
            } else if offset <= 3 || i == self.phases {
                let _ = write!(line, " {:e}", i as f64 * self.slot);
            } else {
                continue;
            }
            if matches!(offset, 1 | 2) {
                let _ = write!(line, " {vdd:e}");
            } else {
                line.push_str(" 0");
            }
        }
        line.push_str(") R=0");
        line
    }
}

fn models(pair: &BalancedPair<'_>, vdd: f64) -> String {
    let mut out =
        String::from("* Recant phase comparison [I] UNCALIBRATED switch and load model\n");
    out.push_str(".options method=gear maxord=1\n");
    out.push_str(".model pass_gate SW(Ron=100 Roff=1e12 Vt=0 Vh=0.1)\n");
    let mut kinds = Vec::new();
    for (_, _, net) in pair.designs() {
        for cell in net.stages.iter().flat_map(|s| &s.cells) {
            if !kinds.contains(&cell.kind) {
                kinds.push(cell.kind);
                cell_model(&mut out, net.family, cell.kind, Some(vdd));
            }
        }
    }
    out
}

fn sources(pair: &BalancedPair<'_>, cfg: SpiceHarnessConfig) -> String {
    let mut out = format!("Vdd vdd 0 DC {:e}\n", cfg.vdd_v);
    stimulus(&mut out, pair.baseline, cfg);
    out
}

fn instance(pair: &BalancedPair<'_>, design: &str, tag: &str) -> String {
    let mut out = format!("X{tag}");
    for k in 0..pair.phases {
        let _ = write!(out, " phi_{tag}_{k}");
    }
    out.push_str(" vdd 0");
    for i in 0..pair.baseline.inputs.len() {
        let _ = write!(out, " in_{i}_t in_{i}_f");
    }
    for i in 0..pair.baseline.outputs.len() {
        let _ = write!(out, " {tag}_out_{i}_t {tag}_out_{i}_f");
    }
    let _ = writeln!(out, " {}_{design}", pair.name);
    for i in 0..pair.baseline.outputs.len() {
        for rail in ["t", "f"] {
            let _ = writeln!(out, "R_{tag}_{i}_{rail} {tag}_out_{i}_{rail} 0 1e12");
        }
    }
    out
}

fn probes(phases: usize, tag: &str, timing: &Timing) -> String {
    let mut out = String::new();
    let window = format!("FROM={:e} TO={:e}", timing.start, timing.stop);
    let mut energies = Vec::new();
    for k in 0..phases {
        let rail = format!("phi_{tag}_{k}");
        let energy = format!("e_{tag}_phi{k}");
        let _ = writeln!(
            out,
            ".MEASURE TRAN {energy} INTEG PAR('-V({rail})*I(V{rail})') {window}"
        );
        let _ = writeln!(
            out,
            ".MEASURE TRAN ipk_{tag}_phi{k} MAX PAR('abs(I(V{rail}))') {window}"
        );
        energies.push(energy);
    }
    let extreme = |op: &str| {
        energies[1..]
            .iter()
            .fold(energies[0].clone(), |a, b| format!("{op}({a},{b})"))
    };
    let _ = writeln!(
        out,
        ".MEASURE TRAN e_{tag}_total PARAM='{}'",
        energies.join("+")
    );
    let _ = writeln!(out, ".MEASURE TRAN e_{tag}_max PARAM='{}'", extreme("max"));
    let _ = writeln!(out, ".MEASURE TRAN e_{tag}_min PARAM='{}'", extreme("min"));
    let _ = writeln!(
        out,
        ".MEASURE TRAN e_{tag}_imbalance PARAM='e_{tag}_max-e_{tag}_min'"
    );
    let _ = writeln!(
        out,
        ".MEASURE TRAN e_{tag}_ratio PARAM='e_{tag}_min > 0 ? e_{tag}_max/e_{tag}_min : -1'"
    );
    out
}

/// Emit two decks in one circuit, sharing only the reference supply, ground
/// and driven inputs. Imbalance is the signed rail energy range in joules.
/// The max/min ratio uses -1 for a nonpositive denominator.
/// The requested cycles are a minimum. Allow both pipelines to fill before probing.
pub fn emit_balanced_spice(
    pair: &BalancedPair<'_>,
    cfg: SpiceHarnessConfig,
) -> Result<String, String> {
    let timing = Timing::new(pair, cfg)?;
    let clocks = &[
        "phi0", "phi1", "phi2", "phi3", "phi4", "phi5", "phi6", "phi7",
    ][..pair.phases];
    let mut out = models(pair, cfg.vdd_v);
    for (design, _, net) in pair.designs() {
        let name = format!("{}_{design}", pair.name);
        out.push_str(&spice_subcircuit(net, &name, clocks));
    }
    out.push_str(&sources(pair, cfg));
    for (design, tag, _) in pair.designs() {
        for k in 0..pair.phases {
            let _ = writeln!(out, "{}", timing.supply(tag, k));
        }
        out.push_str(&instance(pair, design, tag));
    }
    let step = cfg.t_step_s;
    let _ = writeln!(out, ".TRAN {step:e} {:e} 0 {step:e}", timing.stop);
    for (_, tag, _) in pair.designs() {
        out.push_str(&probes(pair.phases, tag, &timing));
    }
    out.push_str(".END\n");
    Ok(out)
}
