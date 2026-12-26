#![doc = "Discovery and execution of project test vectors."]

use crate::args_test::{TestCmd, TestFormat};
use crate::check_gate::{Budgets, budgeted_prepared_located};
use crate::check_prove::{Proofs, prove_contracted};
use crate::exit::Exit;
use crate::inc_store_test::{self, CachedTestOutput, LookupOutcome};
use crate::named_runs;
use crate::project;
use crate::sarif::{self, SarifResult};
use crate::{cost, stages, test_runner_json};
use recant_syntax::contracts::ImportSnapshot;
use std::fs;
use std::path::Path;
use std::time::Instant;

mod budget;
mod doc;
mod doc_report;
mod input;
mod junit;
mod list;
mod vectors;

pub(crate) use budget::PreparedBudget;
pub use input::project_sources;
pub(crate) use input::{discover, discover_any};

#[derive(Default)]
pub(crate) struct FileResult {
    pub path: String,
    pub library: bool,
    pub skipped: bool,
    pub check_ok: bool,
    pub vectors_total: usize,
    pub vectors_passed: usize,
    pub errors: Vec<String>,
    pub proofs: Option<Proofs>,
    pub budgets: Option<Budgets>,
    pub source: Option<String>,
    pub sarif_results: Vec<SarifResult>,
    pub cached: Option<CachedTestOutput>,
    pub stderr: String,
    pub native_build_error: bool,
}

impl FileResult {
    pub fn passed(&self) -> bool {
        if self.skipped {
            return true;
        }
        if let Some(cached) = &self.cached {
            return cached.passed;
        }
        self.check_ok
            && self.errors.is_empty()
            && self.proofs.as_ref().is_none_or(Proofs::ok)
            && self.budgets.as_ref().is_none_or(|b| b.refusals.is_empty())
    }
}

#[derive(Default)]
struct RunMeta {
    imports: ImportSnapshot,
    mir_us: u64,
}

pub(crate) fn command(c: &TestCmd) -> Result<Exit, Exit> {
    let mut suite = input::prepare(c)?;
    if c.doc {
        return doc::command(c, &suite.sources, &mut suite.cache, suite.errors);
    }
    if c.list {
        return list::command(c, &suite.sources, &mut suite.cache, &suite.errors);
    }
    let mut files = Vec::new();
    let mut budgets = budget::BudgetStore::new(suite.has_budgets);
    let stdin_budget_id = suite.sources.iter().find(|s| s.is_stdin).map(|s| {
        let manifest = s
            .manifest
            .as_ref()
            .and_then(|r| r.as_ref().ok())
            .and_then(Option::as_ref);
        cost::located_path_with_manifest(&s.label, s.unnamed_stdin, manifest).0
    });
    let has_stdin_overlay = c.stdin && c.stdin_filepath.is_some();
    budgets.preload(c, &mut suite.errors);
    for source in suite.sources {
        let total_start = Instant::now();
        let mut file = FileResult {
            path: source.label.clone(),
            ..FileResult::default()
        };
        let mut store_ctx = None;
        let mut meta = RunMeta::default();
        let mut phases = recant_syntax::phases::PhaseTimings::default();
        let mut work = recant_meter::Work::default();
        let mut hit = false;
        let result = (|| -> Result<Result<(), (String, bool)>, Exit> {
            let manifest = match &source.manifest {
                Some(Ok(m)) => m.clone(),
                Some(Err(e)) => return Ok(Err((e.clone(), false))),
                None => match project::for_file(&file.path) {
                    Ok(m) => m,
                    Err(e) => return Ok(Err((e, false))),
                },
            };
            let (budgets_path, params_path) =
                match budget::BudgetStore::resolve_paths(c, manifest.as_ref()) {
                    Ok(pair) => pair,
                    Err(e) => return Ok(Err((e, false))),
                };
            let (located_id, prepared_budget) = budgets.prepare(
                &file.path,
                source.unnamed_stdin,
                manifest.as_ref(),
                budgets_path.as_deref(),
                &params_path,
                stdin_budget_id.as_deref(),
                &mut suite.errors,
            );
            let src = match input::load_source(&source, &mut suite.cache)? {
                Ok(src) => src,
                Err(e) => return Ok(Err((e, false))),
            };
            let slot = inc_store_test::prepare(
                c,
                &file.path,
                &source.parse_path,
                &src,
                source.is_stdin,
                has_stdin_overlay,
                budgets_path.as_deref(),
                params_path.as_deref(),
                located_id.as_deref(),
            );
            if let Some(s) = slot.as_ref() {
                match inc_store_test::lookup(c, s, &src) {
                    LookupOutcome::AffectedSkip { library } => {
                        file.skipped = true;
                        file.check_ok = true;
                        file.library = library;
                        hit = true;
                        return Ok(Ok(()));
                    }
                    LookupOutcome::Hit(rec) => {
                        inc_store_test::apply_hit(&mut file, rec);
                        hit = true;
                        return Ok(Ok(()));
                    }
                    LookupOutcome::Miss => {}
                }
            }
            let src_for_store = src.clone();
            let ((run_res, measured_phases), measured_work) = recant_meter::measure(|| {
                if c.trace_phases {
                    recant_syntax::phases::measure(|| {
                        test_source_traced(
                            c,
                            &mut file,
                            &source.parse_path,
                            Some(&manifest),
                            Some(&mut suite.cache),
                            src,
                            prepared_budget,
                            Some(&mut meta),
                        )
                    })
                } else {
                    (
                        test_source_traced(
                            c,
                            &mut file,
                            &source.parse_path,
                            Some(&manifest),
                            Some(&mut suite.cache),
                            src,
                            prepared_budget,
                            Some(&mut meta),
                        ),
                        recant_syntax::phases::PhaseTimings::default(),
                    )
                }
            });
            phases = measured_phases;
            work = measured_work;
            if let Some(s) = slot {
                store_ctx = Some((s, src_for_store, manifest));
            }
            Ok(run_res)
        })()?;
        if let Err((e, recorded)) = result {
            if c.format == TestFormat::Sarif && !recorded {
                file.sarif_results.push(sarif::test_failure(
                    Some(&file.path),
                    None,
                    None,
                    e.clone(),
                ));
            }
            file.errors.push(e);
        }
        if let Some((slot, orig_src, manifest)) = store_ctx {
            inc_store_test::store(
                c,
                &slot,
                &orig_src,
                manifest.as_ref(),
                &meta.imports,
                &file,
                &work,
            );
        }
        if c.trace_phases {
            inc_store_test::emit_test_trace(&file.path, phases, meta.mir_us, total_start, hit);
        }
        let stop = c.fail_fast && !file.passed();
        files.push(file);
        if stop {
            break;
        }
    }
    if c.params.is_some() && !budgets.has_budgets {
        return Err(stages::fail(
            Exit::Usage,
            format!("`--params` needs --budgets {}", crate::args::HINT),
        ));
    }
    let passed = suite.errors.is_empty() && files.iter().all(FileResult::passed);
    let report = match c.format {
        TestFormat::Sarif => sarif::report_test(&files, &suite.errors),
        TestFormat::Junit => junit::report(c, &files, &suite.errors),
        TestFormat::Human | TestFormat::Json => {
            test_runner_json::report(c, &files, &suite.errors, passed)
        }
    };
    stages::say(&report)?;
    Ok(if passed { Exit::Ok } else { Exit::Diagnostics })
}

#[doc = "Check `src` using `parse_path`, an optional pre-validated manifest, and an optional shared source/manifest cache, then run its vectors."]
#[allow(clippy::too_many_arguments)]
pub(crate) fn test_source_at(
    c: &TestCmd,
    file: &mut FileResult,
    parse_path: &Path,
    manifest: Option<&Option<recant_syntax::manifest::Manifest>>,
    cache: Option<&mut crate::doc_cache::DocCache>,
    src: String,
    prepared_budget: Option<PreparedBudget<'_>>,
) -> Result<(), (String, bool)> {
    test_source_traced(
        c,
        file,
        parse_path,
        manifest,
        cache,
        src,
        prepared_budget,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
fn test_source_traced(
    c: &TestCmd,
    file: &mut FileResult,
    parse_path: &Path,
    manifest: Option<&Option<recant_syntax::manifest::Manifest>>,
    cache: Option<&mut crate::doc_cache::DocCache>,
    mut src: String,
    prepared_budget: Option<PreparedBudget<'_>>,
    mut meta: Option<&mut RunMeta>,
) -> Result<(), (String, bool)> {
    let path = file.path.clone();
    let need_layout = named_runs::has_named(&src);
    if let Some(stub) = crate::source_entry::library_stub(&src) {
        file.library = true;
        src.push_str(stub);
    }
    let parsed = match cache {
        Some(cache) => {
            let result = {
                let read = |p: &Path| cache.read(p);
                let has_virtual = |p: &Path| cache.contains(p);
                let opts = recant_syntax::contracts::ParseFileOptions {
                    read: &read,
                    has_virtual: Some(&has_virtual),
                    manifest: manifest.cloned(),
                    known_manifests: &[],
                    capture_layout: need_layout,
                    capture_doc: false,
                    library_stub: None,
                    keep_orig_err: false,
                };
                recant_syntax::contracts::parse_file_configured_cached(
                    parse_path,
                    &src,
                    &opts,
                    cache.manifests(),
                    cache.bad_manifests(),
                )
            };
            match result {
                Ok(parsed) => {
                    cache.merge(&parsed.imports);
                    if let Some(m) = meta.as_deref_mut() {
                        m.imports = parsed.imports.clone();
                    }
                    Ok(parsed)
                }
                Err(err) => {
                    cache.merge(&err.imports);
                    if let Some(m) = meta.as_deref_mut() {
                        m.imports = err.imports;
                    }
                    Err(err.diagnostics)
                }
            }
        }
        None => {
            let read = |p: &Path| fs::read_to_string(p);
            let opts = recant_syntax::contracts::ParseFileOptions {
                read: &read,
                has_virtual: None,
                manifest: manifest.cloned(),
                known_manifests: &[],
                capture_layout: need_layout,
                capture_doc: false,
                library_stub: None,
                keep_orig_err: false,
            };
            match recant_syntax::contracts::parse_file_configured(parse_path, &src, &opts) {
                Ok(parsed) => {
                    if let Some(m) = meta.as_deref_mut() {
                        m.imports = parsed.imports.clone();
                    }
                    Ok(parsed)
                }
                Err(err) => {
                    if let Some(m) = meta.as_deref_mut() {
                        m.imports = err.imports;
                    }
                    Err(err.diagnostics)
                }
            }
        }
    };
    let mir_start = Instant::now();
    let module = parsed.and_then(|parsed| {
        let contracted = parsed.contracted;
        let host_layout = parsed.host_layout;
        recant_mir::lower::lower_contracted(&contracted)
            .map(|(m, map)| (m, map, contracted, host_layout))
    });
    let diagnostics = |ds: &[recant_ast::diag::Diagnostic]| {
        recant_syntax::render::human_all(ds, &src)
            .trim_end()
            .to_owned()
    };
    let (module, map, contracted, captured_layout) = match module {
        Ok(ok) => ok,
        Err(ds) => {
            if let Some(m) = meta.as_deref_mut() {
                m.mir_us = u64::try_from(mir_start.elapsed().as_micros()).unwrap_or(u64::MAX);
            }
            if c.format == TestFormat::Sarif {
                file.sarif_results
                    .extend(sarif::from_diagnostics(&path, &src, &ds));
            }
            return Err((diagnostics(&ds), c.format == TestFormat::Sarif));
        }
    };
    let lines = {
        let checked =
            recant_mir::wf::check(&module).map_err(|e| (format!("R-MIR: {e:?}"), false))?;
        let ds = recant_mir::park::diagnostics(&checked, &map);
        if !ds.is_empty() {
            if let Some(m) = meta.as_deref_mut() {
                m.mir_us = u64::try_from(mir_start.elapsed().as_micros()).unwrap_or(u64::MAX);
            }
            if c.format == TestFormat::Sarif {
                file.sarif_results
                    .extend(sarif::from_diagnostics(&path, &src, &ds));
            }
            return Err((diagnostics(&ds), c.format == TestFormat::Sarif));
        }
        if c.format == TestFormat::Sarif {
            file.source = Some(src.clone());
        }
        file.check_ok = true;
        let opt_module = (c.opt && !c.fast && !file.library)
            .then(|| recant_opt::pipeline::optimize(checked.module()).0);
        let optimized = opt_module
            .as_ref()
            .map(recant_mir::wf::check)
            .transpose()
            .map_err(|e| (format!("optimized R-MIR: {e:?}"), false))?;
        if let Some(m) = meta {
            m.mir_us = u64::try_from(mir_start.elapsed().as_micros()).unwrap_or(u64::MAX);
        }
        if c.zero_burn {
            let target = optimized.as_ref().unwrap_or(&checked).module();
            let map = optimized.is_none().then_some(&map);
            let report = crate::zero_burn::scan(target, map, &src, &contracted.origins);
            if report.burns > 0 {
                let message = format!(
                    "--zero-burn failed: {} burn/unburn instruction(s) in {}",
                    report.burns,
                    report.names.join(", ")
                );
                if c.format == TestFormat::Sarif {
                    let lines = recant_ast::span::Lines::new(&src);
                    let line = (report.sites.iter())
                        .find_map(|s| s.span.filter(|s| s.start <= src.len()))
                        .map(|s| lines.pos(s.start).line);
                    (file.sarif_results).push(sarif::test_failure(
                        Some(&path),
                        line,
                        None,
                        message.clone(),
                    ));
                }
                file.errors.push(message);
            }
        }
        let memory = checked.module().declared_memory(&contracted.arrays);
        vectors::run_all(
            c,
            file,
            &src,
            &checked,
            optimized.as_ref(),
            memory,
            captured_layout.as_ref(),
        )
    };
    if c.prove && !c.fast {
        file.proofs = Some(prove_contracted(&contracted, &src, &lines));
    }
    if let Some(budget) = prepared_budget {
        if file.library {
            return Err((
                format!(
                    "{}: budget names a library without a program entry point",
                    budget.budgets
                ),
                false,
            ));
        }
        let params = budget.params.map_err(|e| {
            (
                format!("budget check failed for {} ({e:?})", budget.budgets),
                false,
            )
        })?;
        file.budgets = Some(
            budgeted_prepared_located(
                &path,
                budget.id,
                budget.root,
                budget.virtual_id,
                &src,
                &contracted,
                module,
                map,
                budget.budgets,
                budget.entries,
                params,
                false,
            )
            .map_err(|e| {
                (
                    format!("budget check failed for {} ({e:?})", budget.budgets),
                    false,
                )
            })?,
        );
    }
    Ok(())
}
