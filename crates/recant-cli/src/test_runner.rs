#![doc = "Discovery and execution of project test vectors."]

use crate::args_test::{TestCmd, TestFormat};
use crate::check_gate::{Budgets, budgeted_prepared_located};
use crate::check_prove::{Proofs, prove_contracted};
use crate::exit::Exit;
use crate::named_runs::{self, NO_MAIN, Names};
use crate::project;
use crate::sarif::{self, SarifResult};
use crate::{cost, energy_budget, stages, test_runner_json};
use recant_ast::runs::runs_with_io;
use recant_energy::Params;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

mod doc;
mod doc_report;
mod input;
mod junit;
mod list;
mod vectors;

pub use input::project_sources;
pub(crate) use input::{discover, discover_any};

#[derive(Default)]
pub(crate) struct FileResult {
    pub path: String,
    pub library: bool,
    pub check_ok: bool,
    pub vectors_total: usize,
    pub vectors_passed: usize,
    pub errors: Vec<String>,
    pub proofs: Option<Proofs>,
    pub budgets: Option<Budgets>,
    pub source: Option<String>,
    pub sarif_results: Vec<SarifResult>,
}

impl FileResult {
    pub fn passed(&self) -> bool {
        self.check_ok
            && self.errors.is_empty()
            && self.proofs.as_ref().is_none_or(Proofs::ok)
            && self.budgets.as_ref().is_none_or(|b| b.refusals.is_empty())
    }
}

pub(crate) struct PreparedBudget<'a> {
    pub(crate) budgets: &'a str,
    pub(crate) entries: Vec<energy_budget::Budget>,
    pub(crate) params: Result<&'a Params, Exit>,
    pub(crate) id: String,
    pub(crate) root: Option<PathBuf>,
    pub(crate) virtual_id: Option<&'a str>,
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
    let mut budget_files: BTreeMap<String, Option<Vec<energy_budget::Budget>>> = BTreeMap::new();
    let mut param_files: BTreeMap<Option<String>, Result<Params, Exit>> = BTreeMap::new();
    let mut has_budgets = suite.has_budgets;
    let stdin_budget_id = suite.sources.iter().find(|s| s.is_stdin).map(|s| {
        let manifest = s
            .manifest
            .as_ref()
            .and_then(|r| r.as_ref().ok())
            .and_then(Option::as_ref);
        cost::located_path_with_manifest(&s.label, s.unnamed_stdin, manifest).0
    });
    if let Some(budgets) = c.budgets.as_deref() {
        load_budgets(budgets, &mut budget_files, &mut suite.errors);
        load_params(c.params.as_deref(), &mut param_files, &mut suite.errors);
    }
    for source in suite.sources {
        let mut file = FileResult {
            path: source.label.clone(),
            ..FileResult::default()
        };
        let result = (|| -> Result<Result<(), (String, bool)>, Exit> {
            let manifest = match &source.manifest {
                Some(Ok(m)) => m.clone(),
                Some(Err(e)) => return Ok(Err((e.clone(), false))),
                None => match project::for_file(&file.path) {
                    Ok(m) => m,
                    Err(e) => return Ok(Err((e, false))),
                },
            };
            let budgets = match project::defaults(manifest.as_ref(), c.budgets.clone(), |m| {
                m.energy.budgets.as_ref()
            }) {
                Ok(b) => b,
                Err(e) => return Ok(Err((e, false))),
            };
            let params_path = match project::defaults(manifest.as_ref(), c.params.clone(), |m| {
                m.energy.params.as_ref()
            }) {
                Ok(p) => p,
                Err(e) => return Ok(Err((e, false))),
            };
            let prepared_budget = if let Some(budgets_path) = budgets.as_deref() {
                has_budgets = true;
                load_params(params_path.as_deref(), &mut param_files, &mut suite.errors);
                if let Some(entries) =
                    load_budgets(budgets_path, &mut budget_files, &mut suite.errors).cloned()
                {
                    let (id, root) = cost::located_path_with_manifest(
                        &file.path,
                        source.unnamed_stdin,
                        manifest.as_ref(),
                    );
                    entries.iter().any(|b| b.program == id).then(|| {
                        let params = match param_files.get(&params_path) {
                            Some(Ok(p)) => Ok(p),
                            Some(Err(e)) => Err(*e),
                            None => Err(Exit::Io),
                        };
                        PreparedBudget {
                            budgets: budgets_path,
                            entries,
                            params,
                            id,
                            root,
                            virtual_id: stdin_budget_id.as_deref(),
                        }
                    })
                } else {
                    None
                }
            } else {
                None
            };
            let src = match input::load_source(&source, &mut suite.cache)? {
                Ok(src) => src,
                Err(e) => return Ok(Err((e, false))),
            };
            Ok(test_source_at(
                c,
                &mut file,
                &source.parse_path,
                Some(&manifest),
                Some(&mut suite.cache),
                src,
                prepared_budget,
            ))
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
        let stop = c.fail_fast && !file.passed();
        files.push(file);
        if stop {
            break;
        }
    }
    if c.params.is_some() && !has_budgets {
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

fn load_budgets<'a>(
    path: &str,
    files: &'a mut BTreeMap<String, Option<Vec<energy_budget::Budget>>>,
    errors: &mut Vec<String>,
) -> Option<&'a Vec<energy_budget::Budget>> {
    files
        .entry(path.to_owned())
        .or_insert_with(|| match energy_budget::read(path, true) {
            Ok(entries) => Some(entries),
            Err(e) => {
                errors.push(e);
                None
            }
        })
        .as_ref()
}

fn load_params(
    path: Option<&str>,
    seen: &mut BTreeMap<Option<String>, Result<Params, Exit>>,
    errors: &mut Vec<String>,
) {
    let key = path.map(str::to_owned);
    seen.entry(key).or_insert_with(|| {
        match crate::profile_energy::params(&crate::args::EnergyOpts {
            params: path.map(str::to_owned),
            cmos_ops: None,
            cmos_rv32: None,
        }) {
            Ok((params, _)) => Ok(params),
            Err(e) => {
                if let Some(p) = path {
                    errors.push(format!("could not load parameters {p} ({e:?})"));
                }
                Err(e)
            }
        }
    });
}

#[doc = "Check `src` using `parse_path`, an optional pre-validated manifest, and an optional shared source/manifest cache, then run its vectors."]
#[allow(clippy::too_many_arguments)]
pub(crate) fn test_source_at(
    c: &TestCmd,
    file: &mut FileResult,
    parse_path: &Path,
    manifest: Option<&Option<recant_syntax::manifest::Manifest>>,
    cache: Option<&mut crate::doc_cache::DocCache>,
    mut src: String,
    prepared_budget: Option<PreparedBudget<'_>>,
) -> Result<(), (String, bool)> {
    let path = &file.path;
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
                    Ok(parsed)
                }
                Err(err) => {
                    cache.merge(&err.imports);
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
            recant_syntax::contracts::parse_file_configured(parse_path, &src, &opts)
                .map_err(|err| err.diagnostics)
        }
    };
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
            if c.format == TestFormat::Sarif {
                file.sarif_results
                    .extend(sarif::from_diagnostics(path, &src, &ds));
            }
            return Err((diagnostics(&ds), c.format == TestFormat::Sarif));
        }
    };
    let mut lines = Vec::new();
    {
        let checked =
            recant_mir::wf::check(&module).map_err(|e| (format!("R-MIR: {e:?}"), false))?;
        let ds = recant_mir::park::diagnostics(&checked, &map);
        if !ds.is_empty() {
            if c.format == TestFormat::Sarif {
                file.sarif_results
                    .extend(sarif::from_diagnostics(path, &src, &ds));
            }
            return Err((diagnostics(&ds), c.format == TestFormat::Sarif));
        }
        if c.format == TestFormat::Sarif {
            file.source = Some(src.clone());
        }
        file.check_ok = true;
        let opt_module =
            (c.opt && !file.library).then(|| recant_opt::pipeline::optimize(checked.module()).0);
        let optimized = opt_module
            .as_ref()
            .map(recant_mir::wf::check)
            .transpose()
            .map_err(|e| (format!("optimized R-MIR: {e:?}"), false))?;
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
                        Some(path),
                        line,
                        None,
                        message.clone(),
                    ));
                }
                file.errors.push(message);
            }
        }
        let memory = checked.module().declared_memory(&contracted.arrays);
        let words = u32::try_from(memory).unwrap_or(u32::MAX);
        let mut targets = vec![vectors::Target::new(&checked, false, words)];
        targets.extend(
            optimized
                .as_ref()
                .map(|o| vectors::Target::new(o, true, words)),
        );
        let mut names: Option<Result<Names, String>> = None;
        for (line_no, line) in src
            .lines()
            .enumerate()
            .filter(|(_, l)| l.starts_with("// run:"))
        {
            file.vectors_total += 1;
            let mut failures = Vec::new();
            let named = named_runs::named(line);
            let names = match (named, file.library) {
                (true, false) => Some(
                    names
                        .get_or_insert_with(|| match captured_layout.as_ref() {
                            Some(Ok(layout)) => {
                                Ok(Names::from_layout(layout.clone(), checked.module()))
                            }
                            Some(Err(ds)) => Err(recant_syntax::render::human_all(ds, &src)
                                .trim_end()
                                .to_owned()),
                            None => Names::new(path, &src, checked.module()),
                        })
                        .as_ref()
                        .map_err(Clone::clone),
                ),
                _ => None,
            };
            let parsed = match (named, file.library, names.clone()) {
                (true, true, _) => Err(NO_MAIN.into()),
                (_, _, Some(n)) => n.and_then(|n| named_runs::line(line, n)),
                _ => runs_with_io(line),
            };
            let layout = names.and_then(Result::ok).map(|n| &n.layout);
            match parsed {
                Err(e) => failures.push(e),
                Ok(parsed) => {
                    for mut r in parsed {
                        if file.library {
                            failures.push(NO_MAIN.into());
                        } else {
                            match r.run.filled(&checked.module().vars, memory) {
                                Err(e) => failures.push(e),
                                Ok(run) => {
                                    r.run = run;
                                    for target in &mut targets {
                                        vectors::vector(
                                            target,
                                            &r,
                                            c.engine,
                                            layout,
                                            &mut failures,
                                        );
                                    }
                                }
                            }
                        }
                        lines.push(r.run);
                    }
                }
            }
            if failures.is_empty() {
                file.vectors_passed += 1;
            }
            for error in failures {
                if c.format == TestFormat::Sarif {
                    let end_col = u32::try_from(line.chars().count() + 1).unwrap_or(u32::MAX);
                    file.sarif_results.push(sarif::test_failure(
                        Some(path),
                        Some(u32::try_from(line_no + 1).unwrap_or(u32::MAX)),
                        Some(end_col),
                        format!("vector {}: {error}", file.vectors_total),
                    ));
                }
                file.errors.push(format!(
                    "line {} vector {}: {error}",
                    line_no + 1,
                    file.vectors_total
                ));
            }
        }
    }
    if c.prove {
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
                path,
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
