#![doc = "Tool-free `.rc` to optical Clements MZI mesh synthesis and unitary verification pipeline."]

use recant_ast::runs::{Outcome, runs};

use crate::emit_rc::{EmitOpts, load_module};
use crate::optical::ClementsMesh;
use crate::optical_sim::verify_cases_against_module;
use crate::optical_synth::synthesize_mesh;
use crate::verilog::is_top_module_name;

#[doc = "Result of optical Clements MZI mesh synthesis from a `.rc` file."]
#[derive(Clone, Debug)]
pub struct OpticalEmitOutput {
    #[doc = "Top-level module identifier."]
    pub top: String,
    #[doc = "Synthesized and scheduled Clements rectangular MZI mesh."]
    pub mesh: ClementsMesh,
    #[doc = "Number of `// run:` vectors verified against the unitary optical simulator."]
    pub verified_vectors: usize,
    #[doc = "True when every verified vector passed conjugate-transpose reverse verification."]
    pub reverse_verified: bool,
    #[doc = "Maximum complex amplitude round-trip error observed across verified vectors."]
    pub max_roundtrip_amp_err: f64,
}

#[doc = "Compile a `.rc` file into a Clements MZI mesh and optionally verify against `// run:` vectors."]
pub fn emit_optical_rc(opts: &EmitOpts) -> Result<OpticalEmitOutput, String> {
    let (src, m) = load_module(&opts.path)?;
    let top = match &opts.top {
        Some(t) => t.clone(),
        None => opts
            .path
            .file_stem()
            .and_then(|s| s.to_str())
            .ok_or_else(|| {
                format!(
                    "{}: non-UTF-8 file stem; pass --top NAME",
                    opts.path.display()
                )
            })?
            .to_string(),
    };
    if !is_top_module_name(&top) {
        return Err(format!(
            "invalid top module name {top:?}; pass --top NAME with a valid ASCII identifier"
        ));
    }
    let mut zero_idx = Vec::with_capacity(opts.zero.len());
    for z in &opts.zero {
        let Some(pos) = m.vars.iter().position(|v| v == z) else {
            return Err(format!(
                "unknown --zero variable {z:?} (declared: {})",
                m.vars.join(", ")
            ));
        };
        if zero_idx.contains(&pos) {
            return Err(format!("duplicate --zero variable {z:?}"));
        }
        zero_idx.push(pos);
    }
    let mesh = synthesize_mesh(&m, opts.width, &zero_idx)?;
    let mut verified_vectors = 0usize;
    let mut reverse_verified = false;
    let mut max_roundtrip_amp_err = 0.0_f64;
    if opts.verify {
        let rs = runs(&src).map_err(|e| format!("{}: {e}", opts.path.display()))?;
        if rs.is_empty() {
            return Err(format!(
                "{}: --verify requires at least one // run: vector",
                opts.path.display()
            ));
        }
        let mask = mesh.mask();
        let mut ok_runs: Vec<(Vec<u32>, Vec<u32>)> = Vec::with_capacity(rs.len());
        for r in &rs {
            if r.horizon {
                return Err(format!(
                    "{}: --verify cannot check a // run: vector with horizon",
                    opts.path.display()
                ));
            }
            if r.start.len() != m.vars.len() {
                return Err(format!(
                    "{}: --verify vector length {} does not match {} store variables",
                    opts.path.display(),
                    r.start.len(),
                    m.vars.len()
                ));
            }
            match &r.want {
                Outcome::Ok(want) => {
                    if want.len() != m.vars.len() {
                        return Err(format!(
                            "{}: --verify result length {} does not match {} store variables",
                            opts.path.display(),
                            want.len(),
                            m.vars.len()
                        ));
                    }
                    ok_runs.push((r.start.clone(), want.clone()));
                }
                Outcome::Stop(why) if why == "SFuel" => continue,
                Outcome::Stop(why) if why == "SAssert" => {
                    let outside_zero = zero_idx.iter().any(|&idx| (r.start[idx] & mask) != 0);
                    if outside_zero {
                        continue;
                    }
                    return Err(format!(
                        "{}: --verify cannot check an in-precondition stopping // run: vector (stop SAssert)",
                        opts.path.display()
                    ));
                }
                Outcome::Stop(why) => {
                    return Err(format!(
                        "{}: --verify cannot check a stopping // run: vector (stop {why})",
                        opts.path.display()
                    ));
                }
            }
        }
        if ok_runs.is_empty() {
            return Err(format!(
                "{}: --verify requires at least one non-stopping // run: vector",
                opts.path.display()
            ));
        }
        max_roundtrip_amp_err = verify_cases_against_module(
            &mesh,
            &m,
            &ok_runs,
            |start, got, masked| {
                format!(
                    "{}: {start:?}: optical forward {got:?} disagrees with // run: result {masked:?}",
                    opts.path.display()
                )
            },
        )?;
        verified_vectors = ok_runs.len();
        reverse_verified = mesh.is_zero_garbage();
    }
    Ok(OpticalEmitOutput {
        top,
        mesh,
        verified_vectors,
        reverse_verified,
        max_roundtrip_amp_err,
    })
}
