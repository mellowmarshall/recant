#![doc = "Synthesize from the selected R-MIR snapshot, including target-optimized modules."]

use crate::args_netlist::{NetlistCmd, Target};
use crate::exit::Exit;
use crate::netlist_cmd::{diagnostic, run_cmos, run_optical};
use crate::stages;
use crate::target_arch::Lowering;
use recant_ast::runs::{Outcome, runs};
use recant_mir::ir::Module;
use recant_netlist::adiabatic::AdiabaticFamily;
use recant_netlist::emit_rc::EmitOutput;
use recant_netlist::optical_emit::OpticalEmitOutput;
use recant_netlist::signoff::{SignoffVerdict, build_netlist_signoff};
use recant_netlist::spice_harness::{SpiceHarnessConfig, emit_adiabatic_spice_harness};
use recant_netlist::{
    adiabatic_emit, adiabatic_lower, adiabatic_sim, netlist, optical_sim, optical_synth, schedule,
    timing, verilog,
};
use recant_syntax::render::string;
use std::path::Path;

pub(crate) fn command(c: &NetlistCmd, src: &str) -> Result<Exit, Exit> {
    let raw = stages::module(&c.file, src, false)?;
    let lowering = Lowering {
        opt: c.opt,
        target: c.arch,
        audit: false,
    };
    let m = lowering.apply(raw)?;
    let zero = c
        .zero
        .iter()
        .map(|name| {
            m.vars.iter().position(|v| v == name).ok_or_else(|| {
                diagnostic(format!(
                    "unknown --zero variable {name:?} (declared: {})",
                    m.vars.join(", ")
                ))
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    let top = c
        .top
        .as_deref()
        .or_else(|| Path::new(&c.file).file_stem()?.to_str())
        .unwrap_or(&m.main.name);
    if !c.report && !verilog::is_top_module_name(top) {
        return Err(diagnostic(format!(
            "invalid top module name {top:?}, pass --top NAME"
        )));
    }
    let vectors = Vectors::read(c, src, &m, &zero).map_err(diagnostic)?;
    if c.report {
        if c.verify {
            vectors.check_graph(
                &m,
                &netlist::generate(&m, c.width, &zero).map_err(diagnostic)?,
            )?;
        }
        return report(c, m, &zero);
    }
    let verified_vectors = vectors.inputs.len();
    match c.target {
        Target::Cmos => {
            let net = netlist::generate(&m, c.width, &zero).map_err(diagnostic)?;
            vectors.check_graph(&m, &net)?;
            let (verilog, stats) =
                verilog::from_schedule(&net, &schedule::schedule(&net), top).map_err(diagnostic)?;
            run_cmos(
                c,
                EmitOutput {
                    top: top.into(),
                    verilog,
                    stats,
                    verified_vectors,
                },
            )
        }
        Target::Optical => {
            let mesh = optical_synth::synthesize_mesh(&m, c.width, &zero).map_err(diagnostic)?;
            let max_roundtrip_amp_err = if c.verify {
                let error = optical_sim::verify_against_module(&mesh, &m, &vectors.inputs)
                    .map_err(diagnostic)?;
                vectors.compare(|x| optical_sim::simulate_forward(&mesh, x).map_err(diagnostic))?;
                error
            } else {
                0.0
            };
            run_optical(
                c,
                OpticalEmitOutput {
                    top: top.into(),
                    reverse_verified: c.verify && mesh.is_zero_garbage(),
                    mesh,
                    verified_vectors,
                    max_roundtrip_amp_err,
                },
            )
        }
        Target::S2lal => s2lal(c, &m, top, &zero, &vectors),
    }
}

fn write(path: &str, text: &str) -> Result<(), Exit> {
    std::fs::write(path, text).map_err(|e| stages::fail(Exit::Io, format!("{path}: {e}")))
}

/// Signoff includes the resource comparison and the coverage of the equivalence checks.
fn report(c: &NetlistCmd, mut m: Module, zero: &[usize]) -> Result<Exit, Exit> {
    if let Some(top) = &c.top {
        m.main.name.clone_from(top);
    }
    let signoff = build_netlist_signoff(&m, c.width, zero, timing::PhaseLoadBudget::default());
    let text = if c.json {
        signoff.to_json()
    } else {
        signoff.to_markdown()
    };
    match &c.out {
        Some(path) => write(path, &text)?,
        None => stages::say(&text)?,
    }
    Ok(match signoff.verdict {
        SignoffVerdict::Pass => Exit::Ok,
        SignoffVerdict::Fail(_) => Exit::Diagnostics,
    })
}

fn s2lal(
    c: &NetlistCmd,
    m: &Module,
    top: &str,
    zero: &[usize],
    vectors: &Vectors,
) -> Result<Exit, Exit> {
    let mut net = adiabatic_lower::lower_module(m, c.width, zero, AdiabaticFamily::S2lal)
        .map_err(diagnostic)?;
    net.name = top.to_owned();
    let timing = timing::analyze_adiabatic(&net).map_err(diagnostic)?;
    if c.verify {
        adiabatic_sim::verify_against_module(&net, m, &vectors.inputs).map_err(diagnostic)?;
        vectors.compare(|x| adiabatic_sim::eval_forward_words(&net, x).map_err(diagnostic))?;
    }
    if c.out.is_some() || !c.json {
        let config = SpiceHarnessConfig {
            vdd_v: 1.0,
            freq_hz: 1e6,
            cycles: 2,
            t_step_s: 1e-9,
        };
        let deck = emit_adiabatic_spice_harness(&net, config).map_err(diagnostic)?;
        match &c.out {
            Some(path) => write(path, &deck)?,
            None => stages::say(&deck)?,
        }
    }
    if c.json {
        let phases = timing
            .phases
            .iter()
            .map(|p| {
                format!(
                    r#"{{"phase":{},"gate_count":{},"total_fets":{}}}"#,
                    string(p.phase),
                    p.gate_count,
                    p.total_fets
                )
            })
            .collect::<Vec<_>>()
            .join(",");
        stages::say(&format!(
            "{{\"schema\":\"recant.netlist.s2lal.v1\",\"target\":\"adiabatic-s2lal\",\"verified_vectors\":{},\"phases\":[{}],\"netlist\":{}}}\n",
            vectors.inputs.len(),
            phases,
            adiabatic_emit::to_json(&net).trim_end()
        ))?;
    }
    Ok(Exit::Ok)
}

#[derive(Default)]
struct Vectors {
    inputs: Vec<Vec<u32>>,
    expected: Vec<Vec<u32>>,
}

impl Vectors {
    fn read(c: &NetlistCmd, src: &str, m: &Module, zero: &[usize]) -> Result<Self, String> {
        let mut vectors = Self::default();
        if !c.verify {
            return Ok(vectors);
        }
        let mask = u32::MAX >> (32 - c.width);
        for run in runs(src).map_err(|e| e.to_string())? {
            if run.horizon || run.start.len() != m.vars.len() {
                return Err("--verify requires full store vectors without horizons".into());
            }
            match run.want {
                Outcome::Ok(want) if want.len() == m.vars.len() => {
                    vectors.inputs.push(run.start);
                    vectors
                        .expected
                        .push(want.into_iter().map(|w| w & mask).collect());
                }
                Outcome::Stop(s) if s == "SFuel" => {}
                Outcome::Stop(s)
                    if s == "SAssert" && zero.iter().any(|&i| run.start[i] & mask != 0) => {}
                _ => {
                    return Err(
                        "--verify requires a non-stopping result of the declared width".into(),
                    );
                }
            }
        }
        if vectors.inputs.is_empty() {
            return Err("--verify requires at least one non-stopping run vector".into());
        }
        Ok(vectors)
    }

    fn compare(&self, forward: impl Fn(&[u32]) -> Result<Vec<u32>, Exit>) -> Result<(), Exit> {
        for (start, want) in self.inputs.iter().zip(&self.expected) {
            let got = forward(start)?;
            if got != *want {
                return Err(diagnostic(format!(
                    "--verify: {start:?} produced {got:?}, expected {want:?}"
                )));
            }
        }
        Ok(())
    }

    fn check_graph(&self, m: &Module, net: &netlist::Netlist) -> Result<(), Exit> {
        if !self.inputs.is_empty() {
            net.verify(m, &self.inputs).map_err(diagnostic)?;
            self.compare(|x| Ok(net.words(&net.mid, &net.values(x))))?;
        }
        Ok(())
    }
}
