//! The stages a command goes through, each one a call of its crate: read
//! the file, parse and check it (recant-syntax), lower it to R-MIR, check
//! the form and the park flags (recant-mir), compile it (recant-backend), and run it on
//! the R-MIR interpreter or on the emulator. A stage that fails says why on
//! stderr and gives the [`Exit`] of the command.

use crate::args::{Engine, HINT, RunOpts};
use crate::exit::Exit;
use recant_ast::diag::Diagnostic;
use recant_ast::runs::Outcome;
use recant_backend::exec::Outcome as Emu;
use recant_backend::{Compiled, compile, compile_mem};
use recant_emu::machine::Dir as EmuDir;
use recant_emu::trace::step_pc;
use recant_mir::interp::{State, Stop, Streams, run_seen_io};
use recant_mir::ir::{Dir, Instr, Module};
use recant_mir::{lower::lower_contracted, park, wf};
use recant_syntax::render::human_all;
use std::path::Path;

/// Say `msg` on stderr as `recant: MSG`, and fail with `exit`.
pub fn fail(exit: Exit, msg: impl std::fmt::Display) -> Exit {
    warn!("recant: {msg}");
    exit
}

/// The source of `file`.
pub fn read(file: &str) -> Result<String, Exit> {
    std::fs::read_to_string(file).map_err(|e| fail(Exit::Io, format!("{file}: {e}")))
}

/// Print `ds` for people on stderr, each line `FILE:LINE:COL: ...`.
pub fn report(file: &str, ds: &[Diagnostic], src: &str) {
    for line in human_all(ds, src).lines() {
        warn!("{file}:{line}");
    }
}

/// The diagnostics of `src`: the syntax tree's (recant-syntax), then, on
/// a program with none, the park-flag check's on its R-MIR
/// (`recant_mir::park`, codes `R-CHG`); with none at all, the lowered
/// module.
pub fn diagnose(src: &str) -> Result<Result<Module, Vec<Diagnostic>>, Exit> {
    diagnosed(None, src, true)
}

/// [`diagnose`] for source read from `file`, resolving relative `import`s.
pub fn diagnose_file(file: &str, src: &str) -> Result<Result<Module, Vec<Diagnostic>>, Exit> {
    diagnosed(Some(file), src, true)
}

/// [`diagnose`]; the park flags only with `flags`.
fn diagnosed(
    file: Option<&str>,
    src: &str,
    flags: bool,
) -> Result<Result<Module, Vec<Diagnostic>>, Exit> {
    let parsed = match file {
        Some(f) => recant_syntax::contracts::parse_file(Path::new(f), src),
        None => recant_syntax::contracts::parse(src),
    };
    let parsed = match parsed {
        Ok(p) => p,
        Err(ds) => return Ok(Err(ds)),
    };
    let (m, map) = match lower_contracted(&parsed) {
        Ok(x) => x,
        Err(ds) => return Ok(Err(ds)),
    };
    if !flags {
        return Ok(Ok(m));
    }
    let ds = checked_links(&m, |c| Ok(park::diagnostics_links(c, &map)))?;
    Ok(if ds.is_empty() { Ok(m) } else { Err(ds) })
}

/// The checked program of `src`, lowered to R-MIR; with `opt`, optimized
/// (`crate::certify::optimized`).
pub fn module(file: &str, src: &str, opt: bool) -> Result<Module, Exit> {
    finish(file, src, opt, diagnosed(Some(file), src, true)?)
}

#[doc = "Checked native compilation products returned from a single parse and import snapshot."]
pub(crate) struct CompiledNative {
    pub(crate) contracted: recant_ast::contracts::Contracted,
    pub(crate) module: Module,
    pub(crate) map: recant_mir::lower::SourceMap,
    pub(crate) denied: crate::analyze_deny::Denied,
    pub(crate) arrays: Vec<recant_ast::contracts::Region>,
    pub(crate) layout: Option<recant_syntax::contracts::CapturedLayout>,
    pub(crate) imports: recant_syntax::contracts::ImportSnapshot,
}

#[doc = "Compile `src` once with display name `display`, import root `parse_path`, and optional pre-validated manifest."]
pub(crate) fn compile_native_with_manifest(
    display: &str,
    parse_path: &Path,
    src: &str,
    opt: bool,
    need_layout: bool,
    manifest: Option<Option<recant_syntax::manifest::Manifest>>,
) -> Result<CompiledNative, Exit> {
    let empty_manifests = std::collections::HashMap::new();
    let empty_bad = std::collections::HashMap::new();
    compile_native_cached(
        display,
        parse_path,
        src,
        opt,
        need_layout,
        manifest,
        &empty_manifests,
        &empty_bad,
        &|p| std::fs::read_to_string(p),
    )
}

#[doc = "Compile `src` once with shared manifest and import caches."]
#[allow(clippy::too_many_arguments)]
pub(crate) fn compile_native_cached(
    display: &str,
    parse_path: &Path,
    src: &str,
    opt: bool,
    need_layout: bool,
    manifest: Option<Option<recant_syntax::manifest::Manifest>>,
    known_manifests: &std::collections::HashMap<
        std::path::PathBuf,
        recant_syntax::manifest::Manifest,
    >,
    bad_manifests: &std::collections::HashMap<std::path::PathBuf, recant_syntax::manifest::Error>,
    read: &(dyn Fn(&Path) -> std::io::Result<String> + Sync),
) -> Result<CompiledNative, Exit> {
    let opts = recant_syntax::contracts::ParseFileOptions {
        read,
        has_virtual: None,
        manifest,
        known_manifests: &[],
        capture_layout: need_layout,
        capture_doc: false,
        library_stub: None,
        keep_orig_err: false,
    };
    let parsed = match recant_syntax::contracts::parse_file_configured_cached(
        parse_path,
        src,
        &opts,
        known_manifests,
        bad_manifests,
    ) {
        Ok(parsed) => parsed,
        Err(err) => {
            report(display, &err.diagnostics, src);
            return Err(Exit::Diagnostics);
        }
    };
    let contracted = parsed.contracted;
    let layout = parsed.host_layout;
    let imports = parsed.imports;
    let denied = crate::analyze_deny::Denied {
        names: contracted.denied.clone(),
        origins: contracted.origins.clone(),
    };
    let arrays = contracted.arrays.clone();
    let (module, map) = lower_checked_module(display, src, opt, &contracted)?;
    Ok(CompiledNative {
        contracted,
        module,
        map,
        denied,
        arrays,
        layout,
        imports,
    })
}

#[doc = "Checked native compilation products returned from a single bindgen parse."]
pub(crate) struct CompiledBindgen {
    pub(crate) module: Module,
    pub(crate) layout: recant_syntax::contracts::CapturedLayout,
    pub(crate) typed_consts: Vec<recant_syntax::const_typed::TypedConst>,
}

#[doc = "Compile `src` once for host binding generation, capturing its layout and optional root constants in the same pass."]
pub(crate) fn compile_bindgen_at(
    display: &str,
    parse_path: &Path,
    src: &str,
    opt: bool,
    capture_consts: bool,
) -> Result<CompiledBindgen, Exit> {
    let parsed =
        match recant_syntax::contracts::parse_file_for_bindgen(parse_path, src, capture_consts) {
            Ok(p) => p,
            Err(ds) => {
                report(display, &ds, src);
                return Err(Exit::Diagnostics);
            }
        };
    let (module, _) = lower_checked_module(display, src, opt, &parsed.contracted)?;
    let layout = parsed
        .host_layout
        .ok_or_else(|| fail(Exit::Internal, "missing host layout for bindgen"))?;
    Ok(CompiledBindgen {
        module,
        layout,
        typed_consts: parsed.typed_consts,
    })
}

fn lower_checked_module(
    display: &str,
    src: &str,
    opt: bool,
    contracted: &recant_ast::contracts::Contracted,
) -> Result<(Module, recant_mir::lower::SourceMap), Exit> {
    let (m, map) = match lower_contracted(contracted) {
        Ok(x) => x,
        Err(ds) => {
            report(display, &ds, src);
            return Err(Exit::Diagnostics);
        }
    };
    let ds = checked_links(&m, |c| Ok(park::diagnostics_links(c, &map)))?;
    if !ds.is_empty() {
        report(display, &ds, src);
        return Err(Exit::Diagnostics);
    }
    let module = if opt {
        crate::certify::optimized(&m)
    } else {
        m
    };
    Ok((module, map))
}

/// [`module`] without the park-flag check: `recant mir`, a view of the
/// lowering, prints a program the check refuses too.
pub fn lowered(file: &str, src: &str, opt: bool) -> Result<Module, Exit> {
    finish(file, src, opt, diagnosed(Some(file), src, false)?)
}

/// The module of a diagnosed program (optimized with `opt`), or its
/// diagnostics reported.
fn finish(
    file: &str,
    src: &str,
    opt: bool,
    r: Result<Module, Vec<Diagnostic>>,
) -> Result<Module, Exit> {
    let ds = match r {
        Ok(m) if opt => return Ok(crate::certify::optimized(&m)),
        Ok(m) => return Ok(m),
        Err(ds) => ds,
    };
    report(file, &ds, src);
    Err(Exit::Diagnostics)
}

/// The park-flag check of a lifted program `m` (function `func` of
/// `file`): it has no source, so each fault names its procedure and R-MIR
/// site, with no line.
pub fn lifted_flags(file: &str, func: &str, m: &Module) -> Result<(), Exit> {
    let faults = checked_links(m, |c| Ok(park::check_links(c).err().unwrap_or_default()))?;
    for f in &faults {
        warn!("{file}: {func}: {f}");
    }
    match faults.is_empty() {
        true => Ok(()),
        false => Err(Exit::Diagnostics),
    }
}

fn report_wf_errors(es: &[wf::WfError]) -> Exit {
    for e in es {
        warn!("recant: R-MIR: {e}");
    }
    fail(
        Exit::Internal,
        "the lowered R-MIR is not well formed (a compiler bug)",
    )
}

/// Run `f` on the checked form of `m`; a lowered module that is not well
/// formed is a compiler bug.
pub fn checked<T>(m: &Module, f: impl FnOnce(&wf::Checked) -> Result<T, Exit>) -> Result<T, Exit> {
    match wf::check(m) {
        Ok(c) => f(&c),
        Err(es) => Err(report_wf_errors(&es)),
    }
}

/// Run `f` on the link-checked form of `m` (without per-value lifetimes); a
/// lowered module that is not well formed is a compiler bug.
pub fn checked_links<T>(
    m: &Module,
    f: impl FnOnce(&wf::CheckedLinks) -> Result<T, Exit>,
) -> Result<T, Exit> {
    match wf::check_links(m) {
        Ok(c) => f(&c),
        Err(es) => Err(report_wf_errors(&es)),
    }
}

/// The PISA-T program of `c`.
pub fn build(c: &wf::Checked) -> Result<Compiled, Exit> {
    compile(c).map_err(|e| fail(Exit::Compile, e))
}

/// The PISA-T program of `c` for a data memory of `msize` words.
pub fn build_mem(c: &wf::Checked, msize: u32) -> Result<Compiled, Exit> {
    compile_mem(c, msize).map_err(|e| fail(Exit::Compile, e))
}

/// The PISA-T program of `c` for a data memory of `msize` words, under
/// the entry contract `zero` (`recant_backend::compile_mem_under`).
pub fn build_under(c: &wf::Checked, msize: u32, zero: &[u32]) -> Result<Compiled, Exit> {
    recant_backend::compile_mem_under(c, msize, zero).map_err(|e| fail(Exit::Compile, e))
}

/// The data memory's size for `recant build`: `--msize`, which a program
/// that uses the data memory must give, at least 1 (with none, every
/// access would stop), else 0.
pub fn msize(m: &Module, given: Option<u32>) -> Result<u32, Exit> {
    match (given, uses_memory(m)) {
        (Some(0), true) => Err(fail(
            Exit::Usage,
            format!("--msize must be at least 1 for a module that uses memory {HINT}"),
        )),
        (Some(n), _) => Ok(n),
        (None, false) => Ok(0),
        (None, true) => Err(fail(
            Exit::Usage,
            format!("the program uses the data memory: give its size with --msize N {HINT}"),
        )),
    }
}

/// The start store of a run: the given one, which must have one word per
/// variable (and, for a program that uses the data memory, may go on with
/// the memory's words: `--store W,W m W,W`), or all 0.
pub fn start(m: &Module, o: &RunOpts) -> Result<Vec<u32>, Exit> {
    let n = m.vars.len();
    match &o.store {
        None => Ok(vec![0; n]),
        Some(s) if s.len() == n || (s.len() > n && uses_memory(m)) => Ok(s.clone()),
        Some(s) => Err(fail(
            Exit::Usage,
            format!(
                "--store has {} words; the program has {n} variables ({}) {HINT}",
                s.len(),
                m.vars.join(" ")
            ),
        )),
    }
}

/// Does any procedure of `m` exchange or xor with the data memory?
pub fn uses_memory(m: &Module) -> bool {
    m.procs.iter().chain([&m.main]).any(|p| {
        p.blocks
            .iter()
            .any(|b| b.body.iter().any(|i| matches!(i, Instr::Mem { .. })))
    })
}

/// Write `text` to stdout; a closed or failing stdout is [`Exit::Io`].
pub fn say(text: &str) -> Result<(), Exit> {
    use std::io::Write;
    let mut o = std::io::stdout().lock();
    o.write_all(text.as_bytes())
        .and_then(|()| o.flush())
        .map_err(|e| fail(Exit::Io, format!("stdout: {e}")))
}

/// Run `main` of `m` as `o` says. Print the result on stdout as a run
/// line's RESULT (or, on the emulator, the trap, `unclean STORE` or the
/// step limit); the exit says how the run ended.
pub fn run(m: &Module, o: &RunOpts, input: &[u32]) -> Result<Exit, Exit> {
    let (line, exit, _) = outcome(m, o, input)?;
    say(&format!("{line}\n"))?;
    Ok(exit)
}

pub(crate) type Finished = (String, Exit, Option<Vec<u32>>);

pub(crate) fn outcome(m: &Module, o: &RunOpts, input: &[u32]) -> Result<Finished, Exit> {
    let (line, exit, last, output) = execute(m, o, input)?;
    Ok((format!("{line}{}", output_suffix(&output)), exit, last))
}

/// A run's line (without its output), exit, final store and output words.
pub(crate) type Executed = (String, Exit, Option<Vec<u32>>, Vec<u32>);

pub(crate) fn execute(m: &Module, o: &RunOpts, input: &[u32]) -> Result<Executed, Exit> {
    let store = start(m, o)?;
    let mut output = Vec::new();
    let mut last = None;
    let (line, exit) = checked(m, |c| match o.engine {
        Engine::Mir => {
            let dir = [Dir::Forward, Dir::Backward][usize::from(o.backward)];
            let start = State::flat(m.vars.len(), &store).ok_or(Exit::Internal)?;
            let mut streams = Streams {
                input: input.iter().copied().collect(),
                output: Vec::new(),
            };
            let run = run_seen_io(c, dir, (o.fuel, o.budget), start, &mut streams, |_| {});
            output = streams.output;
            last = run.as_ref().ok().map(State::words);
            Ok(result(run.map(|s| s.words())))
        }
        Engine::Emu => {
            // the store's words past the variables are the data memory
            let msize = (store.len() - m.vars.len()) as u32;
            let b = build_mem(c, msize)?;
            let dir = [EmuDir::Forward, EmuDir::Backward][usize::from(o.backward)];
            let mut start = b.load(&store, dir);
            start.input.extend(input);
            let run = b.run_observed(start, o.steps, |_| {}, |m| output.clone_from(&m.output));
            if let Emu::Done(ws) = &run {
                last = Some(ws.clone());
            }
            Ok(emulated(&b, run, o.steps))
        }
        Engine::Native => {
            let ran = crate::native_run::execute(m, o.backward, &store, input)?;
            (last, output) = (ran.2, ran.3);
            Ok((ran.0, ran.1))
        }
    })?;
    Ok((line, exit, last, output))
}

pub(crate) fn output_suffix(output: &[u32]) -> String {
    if output.is_empty() {
        String::new()
    } else {
        format!(" out {output:?}")
    }
}

/// An R-MIR result as a run line writes it, and its exit.
pub fn result(r: Result<Vec<u32>, Stop>) -> (String, Exit) {
    match r {
        Ok(ws) => (Outcome::Ok(ws).to_string(), Exit::Ok),
        Err(why) => (
            Outcome::Stop(why.name().to_string()).to_string(),
            Exit::Stop,
        ),
    }
}

/// An emulator outcome as the driver prints it (recant-backend README,
/// Stops), and its exit; where it stopped goes to stderr.
pub fn emulated(b: &Compiled, out: Emu, steps: u64) -> (String, Exit) {
    match out {
        Emu::Done(ws) => result(Ok(ws)),
        Emu::Assert(at) => {
            warn!(
                "recant: TCome at program index {}: an assertion is false (recant-backend README, Stops)",
                step_pc(&at)
            );
            result(Err(Stop::Assert))
        }
        Emu::Trap(t, at) => match b.core_stop(t, &at) {
            // a trap that stands for a core stop prints and exits as the
            // R-MIR engine's stop (recant-backend README, Stops)
            Some(why) => {
                warn!(
                    "recant: {t} at program index {}: {why} (recant-backend README, Stops)",
                    step_pc(&at)
                );
                result(Err(why))
            }
            None => {
                warn!("recant: {t} at program index {}", step_pc(&at));
                (format!("trap {t}"), Exit::Trap)
            }
        },
        Emu::Contract(at) => {
            warn!(
                "recant: the backward run ended at program index {} with a store that breaks the entry-zero contract",
                step_pc(&at)
            );
            ("contract".to_string(), Exit::Trap)
        }
        Emu::Unclean(at) => {
            warn!(
                "recant: the run finished with a register, BR or a data word not 0 (a compiler bug)"
            );
            (
                format!("unclean {}", Outcome::Ok(b.store(&at))),
                Exit::Internal,
            )
        }
        Emu::Limit => (format!("limit {steps}"), Exit::Limit),
    }
}

#[doc = "Checked lowering and source map for execution reports; optimized code has no source map."]
pub fn module_mapped(
    file: &str,
    src: &str,
    opt: bool,
) -> Result<(Module, Option<recant_mir::lower::SourceMap>), Exit> {
    let lowered = recant_syntax::contracts::parse_file(Path::new(file), src)
        .and_then(|p| lower_contracted(&p));
    let (m, map) = match lowered {
        Ok(pair) => pair,
        Err(ds) => {
            report(file, &ds, src);
            return Err(Exit::Diagnostics);
        }
    };
    let ds = checked_links(&m, |c| Ok(park::diagnostics_links(c, &map)))?;
    if !ds.is_empty() {
        report(file, &ds, src);
        return Err(Exit::Diagnostics);
    }
    if opt {
        Ok((crate::certify::optimized(&m), None))
    } else {
        Ok((m, Some(map)))
    }
}
