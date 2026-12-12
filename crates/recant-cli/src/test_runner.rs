#![doc = "Discovery and execution of project test vectors."]

use crate::args_test::{TestCmd, TestFormat};
use crate::check_gate::{Budgets, budgeted};
use crate::check_prove::{Proofs, prove_file};
use crate::exit::Exit;
use crate::named_runs::{self, NO_MAIN, Names};
use crate::project;
use crate::sarif::{self, SarifResult};
use crate::{energy_budget, stages, test_runner_json};
use recant_ast::runs::runs_with_io;
use recant_syntax::manifest::Manifest;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

mod doc;
mod doc_report;
mod junit;
mod list;
mod vectors;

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

fn walk(
    path: &Path,
    explicit: bool,
    paths: &mut BTreeSet<PathBuf>,
    errors: &mut Vec<String>,
) -> std::io::Result<()> {
    let kind = fs::symlink_metadata(path)?.file_type();
    let rc = path.extension().is_some_and(|e| e == "rc");
    if kind.is_symlink() && !explicit && !rc {
        return Ok(());
    }
    let target = if kind.is_symlink() {
        fs::metadata(path)?.file_type()
    } else {
        kind
    };
    if target.is_dir() {
        let excluded = path
            .file_name()
            .is_some_and(|n| n == "target" || n.as_encoded_bytes().starts_with(b"."));
        if !explicit && (kind.is_symlink() || excluded) {
            return Ok(());
        }
        for entry in fs::read_dir(path)? {
            let child = entry?.path();
            if let Err(e) = walk(&child, false, paths, errors) {
                errors.push(format!("{}: {e}", child.display()));
            }
        }
    } else if target.is_file() && rc {
        paths.insert(path.to_owned());
    } else if explicit {
        errors.push(format!(
            "{}: expected a .rc file or directory",
            path.display()
        ));
    }
    Ok(())
}

pub(crate) fn discover(
    args: &[String],
    filter: Option<&str>,
    errors: &mut Vec<String>,
) -> Vec<String> {
    let mut paths = BTreeSet::new();
    for arg in args {
        if let Err(e) = walk(Path::new(arg), true, &mut paths, errors) {
            errors.push(format!("{arg}: {e}"));
        }
    }
    let mut seen = HashSet::new();
    let mut selected = Vec::new();
    for path in paths {
        let Some(name) = path.to_str() else {
            errors.push(format!("{path:?}: the path is not UTF-8"));
            continue;
        };
        if filter.is_some_and(|f| !name.contains(f)) {
            continue;
        }
        match fs::canonicalize(&path) {
            Ok(key) => {
                if seen.insert(key) {
                    selected.push(name.to_owned());
                }
            }
            Err(e) => errors.push(format!("{name}: {e}")),
        }
    }
    errors.sort();
    if selected.is_empty() && errors.is_empty() {
        errors.push("no .rc files matched the selected paths and filter".into());
    }
    selected
}

fn roots(manifest: &Manifest) -> Result<Option<Vec<String>>, String> {
    manifest
        .test_roots
        .as_ref()
        .map(|roots| {
            roots
                .iter()
                .map(|p| project::path_text(manifest.root().join(p)))
                .collect()
        })
        .transpose()
}

/// Discover the files under a project's configured test roots or its root directory.
pub fn project_sources(manifest: &Manifest) -> Result<Vec<String>, String> {
    let paths = roots(manifest)?.unwrap_or(vec![project::path_text(manifest.root().to_owned())?]);
    let mut errors = Vec::new();
    let files = discover(&paths, None, &mut errors);
    if errors.is_empty() {
        Ok(files)
    } else {
        Err(errors.join("\n"))
    }
}

pub(crate) fn command(c: &TestCmd) -> Result<Exit, Exit> {
    let mut errors = Vec::new();
    let default_roots = || -> Result<Vec<String>, String> {
        let project = Manifest::discover(Path::new(".")).map_err(|e| e.to_string())?;
        Ok(project
            .as_ref()
            .map(roots)
            .transpose()?
            .flatten()
            .unwrap_or_else(|| vec![".".into()]))
    };
    let args = if c.paths.is_empty() {
        default_roots().map_err(|e| stages::fail(Exit::Diagnostics, e))?
    } else {
        c.paths.clone()
    };
    let paths = discover(&args, c.filter.as_deref(), &mut errors);
    if c.doc {
        return doc::command(c, &paths, errors);
    }
    if c.list {
        return list::command(c, &paths, &errors);
    }
    let mut files = Vec::new();
    let mut budget_files = BTreeMap::new();
    let mut parameter_files = HashSet::new();
    let mut has_budgets = c.budgets.is_some();
    if let Some(budgets) = c.budgets.as_deref() {
        load_budgets(budgets, &mut budget_files, &mut errors);
        load_params(c.params.as_deref(), &mut parameter_files, &mut errors);
    }
    for path in paths {
        let mut file = FileResult {
            path,
            ..FileResult::default()
        };
        let result = (|| -> Result<(), (String, bool)> {
            let manifest = project::for_file(&file.path).map_err(|e| (e, false))?;
            let budgets = project::defaults(manifest.as_ref(), c.budgets.clone(), |m| {
                m.energy.budgets.as_ref()
            })
            .map_err(|e| (e, false))?;
            let params = project::defaults(manifest.as_ref(), c.params.clone(), |m| {
                m.energy.params.as_ref()
            })
            .map_err(|e| (e, false))?;
            let selected = budgets.as_deref().and_then(|budgets| {
                has_budgets = true;
                load_params(params.as_deref(), &mut parameter_files, &mut errors);
                load_budgets(budgets, &mut budget_files, &mut errors)
                    .contains(&energy_budget::locate(&file.path).0)
                    .then_some(budgets)
            });
            test_file(c, &mut file, selected, params.as_deref())
        })();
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
            format!("\x60--params\x60 needs --budgets {}", crate::args::HINT),
        ));
    }
    let passed = errors.is_empty() && files.iter().all(FileResult::passed);
    let report = match c.format {
        TestFormat::Sarif => sarif::report_test(&files, &errors),
        TestFormat::Junit => junit::report(c, &files, &errors),
        TestFormat::Human | TestFormat::Json => {
            test_runner_json::report(c, &files, &errors, passed)
        }
    };
    stages::say(&report)?;
    Ok(if passed { Exit::Ok } else { Exit::Diagnostics })
}

fn load_budgets<'a>(
    path: &str,
    files: &'a mut BTreeMap<String, HashSet<String>>,
    errors: &mut Vec<String>,
) -> &'a HashSet<String> {
    files
        .entry(path.to_owned())
        .or_insert_with(|| match energy_budget::read(path, true) {
            Ok(entries) => entries.into_iter().map(|b| b.program).collect(),
            Err(e) => {
                errors.push(e);
                HashSet::new()
            }
        })
}

fn load_params(path: Option<&str>, seen: &mut HashSet<String>, errors: &mut Vec<String>) {
    if let Some(path) = path
        && seen.insert(path.to_owned())
        && let Err(e) = crate::profile_energy::params(&crate::args::EnergyOpts {
            params: Some(path.to_owned()),
            cmos_ops: None,
            cmos_rv32: None,
        })
    {
        errors.push(format!("could not load parameters {path} ({e:?})"));
    }
}

fn test_file(
    c: &TestCmd,
    file: &mut FileResult,
    budgets: Option<&str>,
    params: Option<&str>,
) -> Result<(), (String, bool)> {
    let src = fs::read_to_string(&file.path).map_err(|e| (e.to_string(), false))?;
    test_source(c, file, src, budgets, params)
}

/// Check `src` as the text of `file.path` and run its vectors.
pub(crate) fn test_source(
    c: &TestCmd,
    file: &mut FileResult,
    src: String,
    budgets: Option<&str>,
    params: Option<&str>,
) -> Result<(), (String, bool)> {
    let path = PathBuf::from(&file.path);
    test_source_at(c, file, &path, None, None, src, budgets, params)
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
    budgets: Option<&str>,
    params: Option<&str>,
) -> Result<(), (String, bool)> {
    let path = &file.path;
    let need_layout = named_runs::has_named(&src);
    let stub = crate::source_entry::library_stub(&src);
    let parsed = match cache {
        Some(cache) => {
            let result = {
                let read = |p: &Path| cache.read(p);
                let has_virtual = |p: &Path| cache.contains(p);
                let opts = recant_syntax::contracts::ParseFileOptions {
                    read: &read,
                    has_virtual: Some(&has_virtual),
                    manifest: manifest.cloned(),
                    known_manifests: cache.manifests(),
                    capture_layout: need_layout,
                    capture_doc: false,
                    library_stub: stub,
                    keep_orig_err: false,
                };
                recant_syntax::contracts::parse_file_configured(parse_path, &src, &opts)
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
                library_stub: stub,
                keep_orig_err: false,
            };
            recant_syntax::contracts::parse_file_configured(parse_path, &src, &opts)
                .map_err(|err| err.diagnostics)
        }
    };
    let module = match parsed {
        Ok(parsed) => {
            if parsed.used_stub
                && let Some(stub) = stub
            {
                file.library = true;
                src.push_str(stub);
            }
            recant_mir::lower::lower_contracted(&parsed.contracted)
                .map(|(m, map)| (m, map, parsed.contracted.origins, parsed.host_layout))
        }
        Err(ds) => {
            if let Some(stub) = stub {
                file.library = true;
                src.push_str(stub);
            }
            Err(ds)
        }
    };
    let diagnostics = |ds: &[recant_ast::diag::Diagnostic]| {
        recant_syntax::render::human_all(ds, &src)
            .trim_end()
            .to_owned()
    };
    let (module, map, origins, captured_layout) = match module {
        Ok(ok) => ok,
        Err(ds) => {
            if c.format == TestFormat::Sarif {
                file.sarif_results
                    .extend(sarif::from_diagnostics(path, &src, &ds));
            }
            return Err((diagnostics(&ds), c.format == TestFormat::Sarif));
        }
    };
    let checked = recant_mir::wf::check(&module).map_err(|e| (format!("R-MIR: {e:?}"), false))?;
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
        let report = crate::zero_burn::scan(target, map, &src, &origins);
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
    let mut targets = vec![vectors::Target::new(&checked, false)];
    targets.extend(optimized.as_ref().map(|o| vectors::Target::new(o, true)));
    let mut lines = Vec::new();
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
                for r in parsed {
                    if file.library {
                        failures.push(NO_MAIN.into());
                    } else {
                        for target in &mut targets {
                            vectors::vector(target, &r, c.engine, layout, &mut failures);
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
    if c.prove {
        file.proofs = Some(prove_file(path, &src, &lines));
    }
    if let Some(budgets) = budgets {
        if file.library {
            return Err((
                format!("{budgets}: budget names a library without a program entry point"),
                false,
            ));
        }
        file.budgets = Some(
            budgeted(path, budgets, params, false)
                .map_err(|e| (format!("budget check failed for {budgets} ({e:?})"), false))?,
        );
    }
    Ok(())
}
