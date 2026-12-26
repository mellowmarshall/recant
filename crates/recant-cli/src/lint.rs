mod algebraic;
mod burn;
mod cache;
mod cast_types;
mod catalog;
pub(crate) use catalog::RULE_VALUES;
mod cleanup;
pub(crate) mod files;
mod fix;
pub(crate) mod fix_pass;
mod idle;
mod idle_flow;
mod idle_scope;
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
use cache::LintCache;
use recant_ast::ast::Program;
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;
use recant_mir::ir::Module;
use recant_mir::lower::{SourceMap, lower_contracted};
use recant_mir::{park, wf};
use recant_syntax::contracts;
use recant_syntax::manifest::Manifest;
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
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
    /// The declared store words: `ast.vars[..declared]`; the slots follow.
    declared: usize,
    /// The declared data memory a run line may leave out (#2012).
    memory: usize,
    library: bool,
    budgets_ok: bool,
    consts: BTreeMap<String, String>,
    manifest: Option<Manifest>,
    imports: contracts::ImportSnapshot,
    layout: Option<contracts::CapturedLayout>,
}

enum Invalid {
    Source(
        Vec<Diagnostic>,
        Box<(Option<Manifest>, contracts::ImportSnapshot)>,
    ),
    Mir(
        Vec<wf::WfError>,
        Box<(Option<Manifest>, contracts::ImportSnapshot)>,
    ),
}

impl Checked {
    fn from_parsed(
        path: &Path,
        src: &str,
        stub: Option<&str>,
        manifest: Option<Manifest>,
        parsed: contracts::ParsedFile,
    ) -> Result<Self, Invalid> {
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
        let imports = parsed.imports;
        let (mir, map) = match lower_contracted(&contracted) {
            Ok(x) => x,
            Err(ds) => return Err(Invalid::Source(ds, Box::new((manifest, imports)))),
        };
        let checked = match wf::check_links(&mir) {
            Ok(c) => c,
            Err(es) => return Err(Invalid::Mir(es, Box::new((manifest, imports)))),
        };
        let diagnostics = park::diagnostics_links(&checked, &map);
        if !diagnostics.is_empty() {
            return Err(Invalid::Source(diagnostics, Box::new((manifest, imports))));
        }
        let budgets_ok = if contracted.budgets.is_empty() {
            true
        } else {
            let file = path.to_string_lossy();
            let (id, _) = crate::energy_budget::locate_with_manifest(&file, manifest.as_ref());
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
            memory: mir.declared_memory(&contracted.arrays),
            declared: contracted.declared,
            ast: contracted.program,
            mir,
            map,
            library,
            budgets_ok,
            consts,
            manifest,
            imports,
            layout: parsed.host_layout,
        })
    }

    fn read_in(
        path: &Path,
        src: &str,
        cache: &mut LintCache,
        need_layout: bool,
    ) -> Result<Self, Invalid> {
        let manifest = cache.discover(path).map_err(|msg| {
            Invalid::Source(
                vec![Diagnostic::new(Code::Import, Span::default(), msg)],
                Box::new((None, contracts::ImportSnapshot::default())),
            )
        })?;
        let stub = crate::source_entry::library_stub(src);
        let parsed = {
            let read = |p: &Path| cache.read_import(p);
            let opts = contracts::ParseFileOptions {
                read: &read,
                has_virtual: None,
                manifest: Some(manifest.clone()),
                known_manifests: &[],
                capture_layout: need_layout && crate::named_runs::has_named(src),
                capture_doc: true,
                library_stub: stub,
                keep_orig_err: true,
            };
            contracts::parse_file_configured_cached(
                path,
                src,
                &opts,
                cache.manifests(),
                cache.bad_manifests(),
            )
        };
        let parsed = match parsed {
            Ok(parsed) => {
                cache.record_snapshot(&parsed.imports);
                parsed
            }
            Err(err) => {
                cache.record_snapshot(&err.imports);
                return Err(Invalid::Source(
                    err.diagnostics,
                    Box::new((manifest, err.imports)),
                ));
            }
        };
        Self::from_parsed(path, src, stub, manifest, parsed)
    }

    pub(super) fn recheck(
        &self,
        path: &Path,
        src: &str,
        need_layout: bool,
    ) -> Result<Self, Invalid> {
        let stub = crate::source_entry::library_stub(src);
        let read = |p: &Path| self.imports.read(p);
        let opts = contracts::ParseFileOptions {
            read: &read,
            has_virtual: None,
            manifest: Some(self.manifest.clone()),
            known_manifests: self.imports.manifests(),
            capture_layout: need_layout && crate::named_runs::has_named(src),
            capture_doc: true,
            library_stub: stub,
            keep_orig_err: true,
        };
        let empty = HashMap::new();
        let parsed = contracts::parse_file_configured_cached(
            path,
            src,
            &opts,
            &empty,
            self.imports.bad_manifests(),
        )
        .map_err(|err| {
            Invalid::Source(
                err.diagnostics,
                Box::new((self.manifest.clone(), err.imports)),
            )
        })?;
        Self::from_parsed(path, src, stub, self.manifest.clone(), parsed)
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
    let mut cache = LintCache::default();
    let need_layout = c.fix || c.diff;
    for (path, stdin) in &inputs {
        let filename = path.to_string_lossy();
        let (original, source_canon) = if *stdin {
            let mut source = String::new();
            std::io::stdin()
                .lock()
                .read_to_string(&mut source)
                .map_err(|e| stages::fail(Exit::Io, format!("stdin: {e}")))?;
            (source, None)
        } else {
            cache
                .read_source(path)
                .map_err(|e| stages::fail(Exit::Io, format!("{filename}: {e}")))?
        };
        let slot = crate::inc_store_lint::prepare(c, path, &filename, &original, *stdin);
        if let Some(slot) = slot.as_ref()
            && let Some(rec) = crate::inc_store_lint::lookup(slot, &original)
        {
            if !rec.ok {
                errors = true;
                continue;
            }
            if report.push_cached(rec.items) {
                continue;
            }
        }
        let report_start = report.len();
        let (outcome, work) = recant_meter::measure(|| {
            let checked = Checked::read_in(path, &original, &mut cache, need_layout)?;
            let manifest = checked.manifest.clone();
            let imports = checked.imports.clone();
            let fixed = fix::lint(path, &original, checked, params.as_ref(), c, &mut report);
            Ok::<_, Invalid>((fixed, manifest, imports))
        });
        let (fixed, manifest, imports) = match outcome {
            Ok(res) => res,
            Err(Invalid::Source(ds, ctx)) => {
                let (manifest, imports) = *ctx;
                let mut stderr = String::new();
                for line in recant_syntax::render::human_all(&ds, &original).lines() {
                    stderr.push_str(&filename);
                    stderr.push(':');
                    stderr.push_str(line);
                    stderr.push('\n');
                }
                crate::inc_store::write_stderr_raw(&stderr);
                if let Some(slot) = slot.as_ref() {
                    crate::inc_store_lint::store(
                        slot,
                        &original,
                        manifest.as_ref(),
                        &imports,
                        crate::inc_store_lint::LintOutcome {
                            ok: false,
                            stderr,
                            items: Vec::new(),
                        },
                        &work,
                    );
                }
                errors = true;
                continue;
            }
            Err(Invalid::Mir(es, ctx)) => {
                let (manifest, imports) = *ctx;
                let mut stderr = String::new();
                for error in es {
                    stderr.push_str(&format!("{filename}: R-MIR: {error}\n"));
                }
                crate::inc_store::write_stderr_raw(&stderr);
                if let Some(slot) = slot.as_ref() {
                    crate::inc_store_lint::store(
                        slot,
                        &original,
                        manifest.as_ref(),
                        &imports,
                        crate::inc_store_lint::LintOutcome {
                            ok: false,
                            stderr,
                            items: Vec::new(),
                        },
                        &work,
                    );
                }
                errors = true;
                continue;
            }
        };
        if let Some(slot) = slot.as_ref() {
            crate::inc_store_lint::store(
                slot,
                &original,
                manifest.as_ref(),
                &imports,
                crate::inc_store_lint::LintOutcome {
                    ok: true,
                    stderr: String::new(),
                    items: report.snapshot_from(report_start),
                },
                &work,
            );
        }
        match fixed {
            Some(src) if c.diff && src != original => {
                diffs.push_str(&recant_fmt::unified_diff(&filename, &original, &src));
            }
            Some(src) if !c.diff && !stdin => {
                files::replace(path, &original, &src)?;
                cache.replace_source(source_canon, &src);
            }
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
    let mut cache = LintCache::default();
    let checked = match Checked::read_in(path, src, &mut cache, false) {
        Ok(checked) => checked,
        Err(Invalid::Source(ds, _)) => return Err(recant_syntax::render::human_all(&ds, src)),
        Err(Invalid::Mir(es, _)) => {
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
        no_cache: true,
        stdin: false,
        stdin_filepath: None,
    };
    let mut report = render::Report::default();
    fix::lint(path, src, checked, None, &options, &mut report);
    Ok(report.session())
}
