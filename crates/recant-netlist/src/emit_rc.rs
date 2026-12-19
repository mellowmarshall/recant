//! Tool-free `.rc` -> scheduled 2LAL structural Verilog pipeline (`--emit-rc`).
//!
//! Reads a `.rc` file via [`recant_syntax::contracts::parse_file`] and
//! [`recant_mir::lower::lower_contracted`], validates R-MIR well-formedness,
//! expands straight-line procedures (including acyclic `call`/`uncall`),
//! optionally checks `// run:` vectors against the R-MIR interpreter, schedules
//! the netlist at arbitrary depth, and emits structural Verilog plus exact
//! [`Stats`] with zero SPICE/ASAP7/ngspice dependencies.

use std::path::{Path, PathBuf};

use recant_ast::diag::Diagnostic;
use recant_ast::runs::{Outcome, runs};
use recant_mir::ir::Module;
use recant_mir::lower::lower_contracted;
use recant_mir::wf;

use crate::netlist;
use crate::schedule::schedule;
use crate::structural::Stats;
use crate::verilog::{from_schedule, is_top_module_name};

/// Options for `--emit-rc`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmitOpts {
    /// Input `.rc` source path.
    pub path: PathBuf,
    /// Word width in bits (`1..=32`, default `32`).
    pub width: usize,
    /// Store variables fixed to 0 at start (ancillas).
    pub zero: Vec<String>,
    /// Optional explicit Verilog top-level module name (defaults to file stem).
    pub top: Option<String>,
    /// Optional output `.v` file path (defaults to stdout).
    pub out: Option<PathBuf>,
    /// Verify forward and reverse netlist outputs against `// run:` vectors.
    pub verify: bool,
}

/// Result of [`emit_rc`].
#[derive(Debug, Clone)]
pub struct EmitOutput {
    /// Top-level Verilog module name.
    pub top: String,
    /// Emitted structural Verilog text.
    pub verilog: String,
    /// Exact structural counts of the scheduled netlist.
    pub stats: Stats,
    /// Number of `// run:` vectors verified (`0` when `--verify` was not set).
    pub verified_vectors: usize,
}

fn format_diags(path: &Path, ds: &[Diagnostic]) -> String {
    let msgs: Vec<String> = ds.iter().map(|d| d.message.clone()).collect();
    format!("{}: {}", path.display(), msgs.join("; "))
}

/// Parse arguments following `--emit-rc`:
/// `FILE.rc [--width W] [--zero v1,v2] [--top NAME] [--verify] [-o OUT.v]`.
pub fn parse_emit_rc_args(args: &[String]) -> Result<EmitOpts, String> {
    let mut path: Option<PathBuf> = None;
    let mut width: Option<usize> = None;
    let mut zero: Vec<String> = Vec::new();
    let mut top: Option<String> = None;
    let mut out: Option<PathBuf> = None;
    let mut verify = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--width" => {
                if width.is_some() {
                    return Err("duplicate --width flag".into());
                }
                let val = args.get(i + 1).ok_or("--width requires a value (1..=32)")?;
                let w: usize = val.parse().map_err(|_| {
                    format!("invalid --width value {val:?}: expected integer 1..=32")
                })?;
                if w == 0 || w > 32 {
                    return Err(format!("width {w} is out of range 1..=32"));
                }
                width = Some(w);
                i += 2;
            }
            "--zero" => {
                let val = args
                    .get(i + 1)
                    .ok_or("--zero requires a comma-separated list of variable names")?;
                if val.is_empty() {
                    return Err("--zero value cannot be empty".into());
                }
                for name in val.split(',') {
                    if name.is_empty() {
                        return Err(format!("empty variable name in --zero {val:?}"));
                    }
                    zero.push(name.to_string());
                }
                i += 2;
            }
            "--top" => {
                if top.is_some() {
                    return Err("duplicate --top flag".into());
                }
                let val = args.get(i + 1).ok_or("--top requires a module name")?;
                if !is_top_module_name(val) {
                    return Err(format!("invalid Verilog top module name {val:?}"));
                }
                top = Some(val.clone());
                i += 2;
            }
            "-o" | "--out" => {
                if out.is_some() {
                    return Err("duplicate output path flag (-o/--out)".into());
                }
                let val = args.get(i + 1).ok_or("-o/--out requires a file path")?;
                if val.is_empty() {
                    return Err("output path cannot be empty".into());
                }
                out = Some(PathBuf::from(val));
                i += 2;
            }
            "--verify" => {
                verify = true;
                i += 1;
            }
            other if other.starts_with('-') => {
                return Err(format!("unknown --emit-rc option {other:?}"));
            }
            file => {
                if path.is_some() {
                    return Err(format!("unexpected extra argument {file:?}"));
                }
                path = Some(PathBuf::from(file));
                i += 1;
            }
        }
    }
    let path = path.ok_or("missing input .rc file path")?;
    Ok(EmitOpts {
        path,
        width: width.unwrap_or(32),
        zero,
        top,
        out,
        verify,
    })
}

/// Read, parse (with contracts and project imports), lower, and check R-MIR
/// well-formedness for the `.rc` file at `path`.
pub fn load_module(path: &Path) -> Result<(String, Module), String> {
    let src = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let contracted =
        recant_syntax::contracts::parse_file(path, &src).map_err(|ds| format_diags(path, &ds))?;
    let (m, _) = lower_contracted(&contracted).map_err(|ds| format_diags(path, &ds))?;
    wf::check(&m).map_err(|e| format!("{}: R-MIR check failed: {e:?}", path.display()))?;
    Ok((src, m))
}

/// Generate, optionally verify, schedule, structurally check, and emit 2LAL
/// Verilog for a `.rc` file.
pub fn emit_rc(opts: &EmitOpts) -> Result<EmitOutput, String> {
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
            "invalid Verilog top module name {top:?}; pass --top NAME with a valid ASCII Verilog identifier"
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
    let net = netlist::generate(&m, opts.width, &zero_idx)?;
    let mut verified_vectors = 0usize;
    if opts.verify {
        let rs = runs(&src).map_err(|e| format!("{}: {e}", opts.path.display()))?;
        if rs.is_empty() {
            return Err(format!(
                "{}: --verify requires at least one // run: vector",
                opts.path.display()
            ));
        }
        let mask = net.mask();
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
        let vectors: Vec<Vec<u32>> = ok_runs.iter().map(|(s, _)| s.clone()).collect();
        net.verify(&m, &vectors)?;
        for (start, want) in &ok_runs {
            let vals = net.values(start);
            let got = net.words(&net.mid, &vals);
            let masked: Vec<u32> = want.iter().map(|w| w & mask).collect();
            if got != masked {
                return Err(format!(
                    "{}: {start:?}: forward half {got:?} disagrees with // run: result {masked:?}",
                    opts.path.display()
                ));
            }
        }
        verified_vectors = ok_runs.len();
    }
    let sched = schedule(&net);
    let (verilog, stats) = from_schedule(&net, &sched, &top)?;
    Ok(EmitOutput {
        top,
        verilog,
        stats,
        verified_vectors,
    })
}
