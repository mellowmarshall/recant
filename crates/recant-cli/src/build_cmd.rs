//! `recant build`: compile a program to PISA-T assembly, with its data
//! memory sized from the declared arrays, optional statistics
//! ([`crate::build_stats`]) and the `--zero-burn` gate.

use crate::build_stats::{Report, Stats, json};
use crate::check_snapshot::{self, Input};
use crate::energy_programs::Costed;
use crate::exit::Exit;
use crate::opt_park::Park;
use crate::opt_pebble::{self, Gate, Opt, Pebble};
use crate::stages;
use recant_ast::contracts::{Contracted, Region};
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::runs::word;
use recant_ast::span::Span;
use recant_backend::Compiled;
use recant_mir::ir::Module;
use recant_mir::lower::SourceMap;
use recant_syntax::manifest::Manifest;
use std::path::{Path, PathBuf};

/// `build FILE|- [-o OUT] [--opt [--opt-pebble]] [--msize N] [--budgets FILE] [--stats] [--json] [--zero-burn] [--stdin-filepath PATH]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuildArgs {
    /// The file; empty when the input is standard input.
    pub file: String,
    /// The output file; `None` is stdout.
    pub out: Option<String>,
    #[doc = "Write native C99 (`--emit c`) instead of PISA-T assembly."]
    pub emit_c: bool,
    #[doc = "The rewrites of `--opt`, `--opt-pebble`, `--opt-park` and `--opt-sched`."]
    pub opt: Opt,
    /// The data memory's size; `None` takes the declared arrays' size.
    pub msize: Option<u32>,
    /// The budget file (`crate::energy_budget`).
    pub budgets: Option<String>,
    /// Print the build statistics.
    pub stats: bool,
    /// Print one `recant.build.v1` object.
    pub json: bool,
    /// Refuse a program that holds a `BURN`.
    pub zero_burn: bool,
    /// Read the one source from standard input (`-`).
    pub stdin: bool,
    /// The name of standard input in the output; its directory resolves
    /// imports and finds its project.
    pub stdin_filepath: Option<String>,
}

impl BuildArgs {
    /// The input's name: the file, or the name of standard input.
    pub fn path(&self) -> &str {
        if self.stdin {
            self.stdin_filepath.as_deref().unwrap_or("-")
        } else {
            &self.file
        }
    }
}

/// The [`BuildArgs`] of the one input (`files`, or standard input when
/// `stdin_count` is 1) and the flags `get` finds.
pub(crate) fn parse<'a>(
    mut files: Vec<String>,
    stdin_count: usize,
    get: &impl Fn(&str) -> Option<Option<&'a str>>,
) -> Result<BuildArgs, String> {
    let val = |f: &str| get(f).flatten();
    if stdin_count > 1 {
        return Err("stdin `-` cannot be given twice".into());
    }
    let stdin = stdin_count == 1;
    if let Some(second) = files.get(1) {
        return Err(format!("a second file `{second}`"));
    }
    if let (true, Some(file)) = (stdin, files.first()) {
        return Err(format!(
            "stdin `-` and the file `{file}` together: `build` takes one input"
        ));
    }
    if !stdin && files.is_empty() {
        return Err("no input file".into());
    }
    let stdin_filepath = val("--stdin-filepath");
    if get("--stdin-filepath").is_some() {
        if stdin_filepath.is_none_or(str::is_empty) {
            return Err("--stdin-filepath needs a non-empty PATH".into());
        }
        if !stdin {
            return Err("--stdin-filepath requires stdin `-`".into());
        }
    }
    if val("-o") == Some("") {
        return Err("-o needs a file path".into());
    }
    let emit_c = crate::cgen_cmd::emit_flag(val("--emit"), get)?;
    Ok(BuildArgs {
        file: files.pop().unwrap_or_default(),
        out: val("-o").map(String::from),
        emit_c,
        opt: Opt::of(get)?,
        msize: val("--msize")
            .map(|v| word(v).map_err(|e| format!("--msize: {e}")))
            .transpose()?,
        budgets: val("--budgets").map(String::from),
        stats: get("--stats").is_some(),
        json: get("--json").is_some(),
        zero_burn: get("--zero-burn").is_some(),
        stdin,
        stdin_filepath: stdin_filepath.map(str::to_owned),
    })
}

pub(crate) struct PreparedBuild {
    pub(crate) contracted: Contracted,
    pub(crate) module: Module,
    pub(crate) map: SourceMap,
    pub(crate) manifest: Option<Manifest>,
}

fn read_input(a: &BuildArgs) -> Result<Input, Exit> {
    if a.stdin {
        Input::read_stdin(a.path(), a.stdin_filepath.is_none())
    } else {
        Input::read_file(&a.file)
    }
}

pub(crate) fn prepare(input: &Input) -> Result<PreparedBuild, Exit> {
    let dir = check_snapshot::context_dir(&input.context);
    let manifest = match Manifest::discover(dir) {
        Ok(m) => m,
        Err(e) => {
            let ds = [Diagnostic::new(
                Code::Import,
                Span::default(),
                e.to_string(),
            )];
            stages::report(&input.display, &ds, &input.src);
            return Err(Exit::Diagnostics);
        }
    };
    let read_fs = |p: &Path| std::fs::read_to_string(p);
    match check_snapshot::compile_once(
        &input.context,
        &input.src,
        &read_fs,
        manifest.clone(),
        &[],
        false,
    )? {
        Ok(pass) => Ok(PreparedBuild {
            contracted: pass.contracted,
            module: pass.module,
            map: pass.map,
            manifest,
        }),
        Err((ds, _)) => {
            stages::report(&input.display, &ds, &input.src);
            Err(Exit::Diagnostics)
        }
    }
}

fn locate(input: &Input, manifest: Option<&Manifest>) -> (String, Option<PathBuf>) {
    if input.unnamed_stdin {
        return ("-".to_owned(), None);
    }
    let located = crate::energy_budget::locate_resolved(&input.identity, manifest);
    if located.1.is_some() {
        return located;
    }
    if input.stdin && !input.identity_canonical {
        return (input.display.clone(), None);
    }
    located
}

fn declared(arrays: &[Region]) -> Option<u32> {
    recant_ast::contracts::declared_words(arrays).filter(|&n| n > 0)
}

fn gate_budgets(
    input: Input,
    prepared: PreparedBuild,
    budgets_file: Option<&str>,
) -> Result<(Module, Option<u32>, Gate), Exit> {
    let need = declared(&prepared.contracted.arrays);
    let (id, root) = locate(&input, prepared.manifest.as_ref());
    let path = crate::project::defaults(
        prepared.manifest.as_ref(),
        budgets_file.map(String::from),
        |m| m.energy.budgets.as_ref(),
    )
    .map_err(|e| stages::fail(Exit::Usage, e))?;
    let mut bs = crate::cost::budgets(path.as_deref(), root.as_deref())?;
    let has_external = bs.iter().any(|b| b.program == id);
    let has_source = !prepared.contracted.budgets.is_empty();
    if !has_external && !has_source {
        return Ok((prepared.module, need, None));
    }
    let costed = Costed::new(id, prepared.module, Some((input.src, prepared.map)));
    if has_source {
        let src = costed.source.as_ref().map_or("", |(s, _)| s.as_str());
        bs.extend(crate::source_budget::read_contracted(
            &input.display,
            src,
            &prepared.contracted,
            &costed,
        ));
    }
    let notes = crate::cost::refused(&costed, &bs)?;
    for n in &notes {
        warn!("{}", n.human());
    }
    if !notes.is_empty() {
        return Err(Exit::Diagnostics);
    }
    let gate = Some((costed.id.clone(), bs));
    Ok((costed.module, need, gate))
}

fn msize(m: &Module, given: Option<u32>, need: Option<u32>) -> Result<u32, Exit> {
    match (need.filter(|_| m.uses_memory()), given) {
        (None, given) => stages::msize(m, given),
        (Some(req), None) => Ok(req),
        (Some(req), Some(n)) if n < req => Err(stages::fail(
            Exit::Usage,
            format!(
                "--msize {n} is below the declared array memory size {req} {}",
                crate::args::HINT
            ),
        )),
        (Some(_), Some(n)) => Ok(n),
    }
}

fn pebble_of(a: &BuildArgs, input: &Input, prepared: &PreparedBuild) -> Option<Pebble> {
    let parts = (input.src.as_str(), &prepared.contracted);
    Pebble::new(a.opt, a.path(), None, parts, &prepared.module)
}

fn park_of(a: &BuildArgs, input: &Input, prepared: &PreparedBuild) -> Option<Park> {
    let parts = (input.src.as_str(), &prepared.contracted);
    Park::new(a.opt, a.path(), parts, &prepared.module)
}

pub(crate) fn compile_prepared(
    a: &BuildArgs,
    input: Input,
    prepared: PreparedBuild,
) -> Result<(Compiled, u32), Exit> {
    let pebble = pebble_of(a, &input, &prepared);
    let park = park_of(a, &input, &prepared);
    let (raw, need, gate) = gate_budgets(input, prepared, a.budgets.as_deref())?;
    let pebble = pebble.map(|p| p.gated(gate.clone()));
    let park = park.map(|p| p.gated(gate));
    let m = opt_pebble::optimized(a.opt, pebble.as_ref(), park.as_ref(), raw)?;
    let msize = msize(&m, a.msize, need)?;
    let compiled = stages::checked(&m, |c| stages::build_mem(c, msize))?;
    Ok((compiled, msize))
}

/// `recant build`.
pub fn command(a: &BuildArgs) -> Result<Exit, Exit> {
    let name = a.path();
    let input = read_input(a)?;
    let prepared = prepare(&input)?;
    if a.emit_c {
        let pebble = pebble_of(a, &input, &prepared);
        let park = park_of(a, &input, &prepared);
        let (raw, need, gate) = gate_budgets(input, prepared, a.budgets.as_deref())?;
        let pebble = pebble.map(|p| p.gated(gate.clone()));
        let park = park.map(|p| p.gated(gate));
        return crate::cgen_cmd::write(a, raw, need, pebble.as_ref(), park.as_ref());
    }
    let (compiled, msize) = compile_prepared(a, input, prepared)?;
    let stats = Stats::of(&compiled);
    let refused = a.zero_burn && stats.burns() > 0;
    if !refused && let Some(o) = &a.out {
        std::fs::write(o, &compiled.asm)
            .map_err(|e| stages::fail(Exit::Io, format!("{o}: {e}")))?;
    }
    if a.json {
        let asm = (!refused && a.out.is_none()).then_some(compiled.asm.as_str());
        let report = Report {
            ok: !refused,
            file: name,
            out: a.out.as_deref(),
            opt: a.opt.on(),
            opt_pebble: a.opt.pebble,
            opt_park: a.opt.park,
            opt_sched: a.opt.sched,
            msize,
            asm,
        };
        stages::say(&json(&stats, &report))?;
    } else if refused {
        warn!(
            "recant: error: --zero-burn failed: compiled program contains {} burn instruction(s)",
            stats.burns()
        );
    } else {
        if a.out.is_none() {
            stages::say(&compiled.asm)?;
        }
        if a.stats {
            let text = stats.human(name, msize);
            match a.out {
                None => warn!("{}", text.trim_end()),
                Some(_) => stages::say(&text)?,
            }
        }
    }
    match refused {
        true => Err(Exit::Diagnostics),
        false => Ok(Exit::Ok),
    }
}

#[cfg(test)]
mod tests;
