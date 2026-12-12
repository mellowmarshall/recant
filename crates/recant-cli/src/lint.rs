mod algebraic;
mod burn;
mod cast_types;
mod catalog;
pub(crate) use catalog::RULE_VALUES;
mod cleanup;
pub(crate) mod files;
mod fix;
mod idle;
mod idle_flow;
mod modern;
mod render;
mod rules;
mod sarif;
mod statement_edit;
mod uncompute;
mod uncompute_const;
mod uncompute_scope;
mod uncompute_walk;

use crate::args_lint::LintCmd;
use crate::exit::Exit;
use crate::stages;
use recant_ast::ast::Program;
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;
use recant_mir::ir::Module;
use recant_mir::lower::{SourceMap, lower_contracted};
use recant_mir::{park, wf};
use recant_syntax::contracts;
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Rule {
    ManualUncompute,
    AvoidableBurn,
    IdlePark,
    RedundantFi,
    RedundantSkip,
    IdentityCast,
    ZeroUpdate,
    InversePair,
    UnusedConstMut,
    RedundantRotate,
    UnusedLocal,
    SelfSwap,
    DoubleSwap,
    UnusedConstLet,
    EmptyElse,
    RedundantMatchGuard,
    RedundantAssert,
    DoubleNegation,
    ZeroShift,
    EmptyWith,
    IdentityOp,
    RedundantBoolCmp,
    SelfComparison,
    IdempotentOp,
    SelfCancel,
    RedundantBoolLogic,
    NoopConstAssign,
}

struct Edit {
    span: Span,
    replacement: String,
}

struct Finding {
    rule: Rule,
    span: Span,
    message: String,
    suggestion: String,
    edit: Option<Edit>,
}

struct Checked {
    ast: Program,
    mir: Module,
    map: SourceMap,
    library: bool,
    budgets_ok: bool,
    consts: BTreeMap<String, String>,
}

enum Invalid {
    Source(Vec<Diagnostic>),
    Mir(Vec<wf::WfError>),
}

impl Checked {
    fn read(path: &Path, src: &str) -> Result<Self, Invalid> {
        let stub = crate::source_entry::library_stub(src);
        let read = |p: &Path| std::fs::read_to_string(p);
        let opts = contracts::ParseFileOptions {
            read: &read,
            has_virtual: None,
            manifest: None,
            known_manifests: &[],
            capture_layout: false,
            capture_doc: true,
            library_stub: stub,
            keep_orig_err: true,
        };
        let parsed = contracts::parse_file_configured(path, src, &opts)
            .map_err(|err| Invalid::Source(err.diagnostics))?;
        let library = parsed.used_stub;
        let parse_src = if library {
            Cow::Owned(format!("{src}{}", stub.unwrap_or_default()))
        } else {
            Cow::Borrowed(src)
        };
        let consts = parsed
            .doc_surface
            .map(|surface| surface.const_values)
            .unwrap_or_default();
        let contracted = parsed.contracted;
        let (mir, map) = lower_contracted(&contracted).map_err(Invalid::Source)?;
        let checked = wf::check_links(&mir).map_err(Invalid::Mir)?;
        let diagnostics = park::diagnostics_links(&checked, &map);
        if !diagnostics.is_empty() {
            return Err(Invalid::Source(diagnostics));
        }
        let budgets_ok = if contracted.budgets.is_empty() {
            true
        } else {
            let file = path.to_string_lossy();
            let (id, _) = crate::energy_budget::locate(&file);
            let costed = crate::energy_programs::Costed::new(
                id,
                mir.clone(),
                Some((parse_src.to_string(), map.clone())),
            );
            crate::source_budget::diagnostics_checked(&file, &parse_src, &contracted, &costed)
                .map(|ds| ds.is_empty())
                .unwrap_or(false)
        };
        Ok(Self {
            ast: contracted.program,
            mir,
            map,
            library,
            budgets_ok,
            consts,
        })
    }
}

pub(crate) fn command(c: &LintCmd) -> Result<Exit, Exit> {
    let mut inputs: Vec<(PathBuf, bool)> = files::discover(&c.paths)?
        .into_iter()
        .map(|path| (path, false))
        .collect();
    if c.stdin {
        inputs.push((c.stdin_filepath.as_deref().unwrap_or("-").into(), true));
    }
    let params = idle::params(c.params.as_deref())?;
    let mut report = render::Report::default();
    let mut errors = false;
    let mut diffs = String::new();
    for (path, stdin) in &inputs {
        let filename = path.to_string_lossy();
        let original = if *stdin {
            let mut source = String::new();
            std::io::stdin()
                .lock()
                .read_to_string(&mut source)
                .map_err(|e| stages::fail(Exit::Io, format!("stdin: {e}")))?;
            source
        } else {
            std::fs::read_to_string(path)
                .map_err(|e| stages::fail(Exit::Io, format!("{filename}: {e}")))?
        };
        let checked = match Checked::read(path, &original) {
            Ok(checked) => checked,
            Err(Invalid::Source(ds)) => {
                stages::report(&filename, &ds, &original);
                errors = true;
                continue;
            }
            Err(Invalid::Mir(es)) => {
                for error in es {
                    warn!("{filename}: R-MIR: {error}");
                }
                errors = true;
                continue;
            }
        };
        let fixed = fix::lint(path, &original, checked, params.as_ref(), c, &mut report);
        match fixed {
            Some(src) if c.diff && src != original => {
                diffs.push_str(&recant_fmt::unified_diff(&filename, &original, &src));
            }
            Some(src) if !c.diff && !stdin => files::replace(path, &original, &src)?,
            _ => {}
        }
    }
    if c.diff {
        stages::say(&diffs)?;
        let ok = !errors && diffs.is_empty() && report.remaining() == 0;
        if report.remaining() > 0 {
            eprint!("{}", report.unfixed_human());
        }
        return Ok(if ok { Exit::Ok } else { Exit::Diagnostics });
    }
    let ok = !errors && report.remaining() == 0;
    stages::say(&report.output(inputs.len(), ok, c.format))?;
    Ok(if ok { Exit::Ok } else { Exit::Diagnostics })
}

pub(crate) fn session(path: &Path, src: &str) -> Result<(String, String), String> {
    let checked = match Checked::read(path, src) {
        Ok(checked) => checked,
        Err(Invalid::Source(ds)) => return Err(recant_syntax::render::human_all(&ds, src)),
        Err(Invalid::Mir(es)) => {
            let lines: Vec<String> = es.iter().map(|e| format!("R-MIR: {e}")).collect();
            return Err(lines.join("\n"));
        }
    };
    let options = LintCmd {
        paths: Vec::new(),
        fix: false,
        diff: false,
        format: crate::sarif::OutputFormat::Json,
        rules: Rule::ALL.to_vec(),
        params: None,
        stdin: false,
        stdin_filepath: None,
    };
    let mut report = render::Report::default();
    fix::lint(path, src, checked, None, &options, &mut report);
    Ok(report.session())
}
