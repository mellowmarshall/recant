#![doc = "One-shot `recant fix`: verified `lint --fix` followed by canonical `fmt`."]

use crate::args_fix::FixCmd;
use crate::exit::Exit;
use crate::lint::files as lint_files;
use crate::lint::fix_pass::{self, FixInvalid, FixPass};
use crate::{stages, test_runner};
use recant_ast::diag::Diagnostic;
use recant_ast::span::Lines;
use recant_syntax::manifest::Manifest;
use recant_syntax::render::string;
use std::path::{Path, PathBuf};

struct FileEntry {
    path: String,
    changed: bool,
    lint_fixes: usize,
    formatted: bool,
    remaining_lints: usize,
    remaining_diagnostics: usize,
    diff: Option<String>,
}

fn discover_inputs(paths: &[String]) -> Result<Vec<PathBuf>, Exit> {
    if !paths.is_empty() {
        return lint_files::discover(paths);
    }
    match Manifest::discover(Path::new(".")).map_err(|e| stages::fail(Exit::Io, e.to_string()))? {
        Some(manifest) => {
            let found =
                test_runner::project_sources(&manifest).map_err(|e| stages::fail(Exit::Io, e))?;
            Ok(found.into_iter().map(PathBuf::from).collect())
        }
        None => lint_files::discover(&[".".into()]),
    }
}

fn diag_json(file: &str, d: &Diagnostic, lines: &Lines<'_>) -> String {
    let pos = lines.pos(d.span.start);
    format!(
        "{{\"file\":{},\"code\":{},\"name\":{},\"line\":{},\"column\":{},\"message\":{}}}",
        string(file),
        string(&d.code.id()),
        string(d.code.name()),
        pos.line,
        pos.col,
        string(&d.message),
    )
}

fn mir_diag_json(file: &str, message: &str) -> String {
    format!(
        "{{\"file\":{},\"code\":\"R-MIR\",\"name\":\"mir-wf\",\"line\":null,\"column\":null,\"message\":{}}}",
        string(file),
        string(message),
    )
}

struct FixSummary {
    files_scanned: usize,
    lint_fixes_total: usize,
    formatting_changes: usize,
    remaining_lints: usize,
    remaining_diagnostics: usize,
}

fn render_json(
    mode: &str,
    ok: bool,
    summary: &FixSummary,
    entries: &[FileEntry],
    lint_items: &[String],
    diagnostics: &[String],
) -> String {
    let write_mode = mode == "write";
    let files_changed = entries.iter().filter(|e| e.changed).count();
    let lint_fixes_applied = if write_mode {
        summary.lint_fixes_total
    } else {
        0
    };
    let lint_fixes_pending = if write_mode {
        0
    } else {
        summary.lint_fixes_total
    };
    let files_json: Vec<String> = entries
        .iter()
        .map(|e| {
            let diff_field = match &e.diff {
                Some(d) if e.changed => format!(",\"diff\":{}", string(d)),
                _ => String::new(),
            };
            format!(
                "{{\"path\":{},\"changed\":{},\"lint_fixes\":{},\"formatted\":{},\"remaining_lints\":{},\"remaining_diagnostics\":{}{diff_field}}}",
                string(&e.path),
                e.changed,
                e.lint_fixes,
                e.formatted,
                e.remaining_lints,
                e.remaining_diagnostics,
            )
        })
        .collect();
    format!(
        "{{\"schema\":\"recant.fix.v1\",\"mode\":{},\"ok\":{ok},\"clean\":{ok},\"files_scanned\":{},\"files_changed\":{files_changed},\"lint_fixes_applied\":{lint_fixes_applied},\"lint_fixes_pending\":{lint_fixes_pending},\"formatting_changes\":{},\"remaining_lints\":{},\"remaining_diagnostics\":{},\"files\":[{}],\"lints\":[{}],\"diagnostics\":[{}]}}\n",
        string(mode),
        summary.files_scanned,
        summary.formatting_changes,
        summary.remaining_lints,
        summary.remaining_diagnostics,
        files_json.join(","),
        lint_items.join(","),
        diagnostics.join(","),
    )
}

pub(crate) fn command(c: &FixCmd) -> Result<Exit, Exit> {
    let inputs = discover_inputs(&c.paths)?;
    let params = fix_pass::idle_params(c.params.as_deref())?;
    let mut cache = fix_pass::new_cache();
    let mode = if c.check {
        "check"
    } else if c.diff {
        "diff"
    } else {
        "write"
    };
    let write_mode = !c.check && !c.diff;
    let mut entries = Vec::with_capacity(inputs.len());
    let mut lint_items = Vec::new();
    let mut diagnostics = Vec::new();
    let mut diffs = String::new();
    let mut unfixed_human = String::new();
    let mut lint_fixes_total = 0usize;
    let mut formatting_changes = 0usize;
    let mut remaining_lints = 0usize;
    let mut remaining_diagnostics = 0usize;

    for path in &inputs {
        let filename = path.to_string_lossy().into_owned();
        let (original, source_canon) = cache
            .read_source(path)
            .map_err(|e| stages::fail(Exit::Io, format!("{filename}: {e}")))?;
        match fix_pass::fix_one(
            &mut cache,
            path,
            &original,
            params.as_ref(),
            &c.rules,
            write_mode,
        ) {
            Ok(FixPass {
                fixed_src,
                lint_fixes,
                remaining_lints: mut file_rem_lints,
                fixed_items_json,
                mut unfixed_items_json,
                unfixed_human: mut file_unfixed,
            }) => {
                let after_lint = fixed_src.as_deref().unwrap_or(&original);
                match recant_fmt::format_str(after_lint) {
                    Ok(canonical) => {
                        let formatted = canonical != after_lint;
                        let changed = canonical != original;
                        let diff_text = if c.diff && changed {
                            let d = recant_fmt::unified_diff(&filename, &original, &canonical);
                            diffs.push_str(&d);
                            Some(d)
                        } else {
                            None
                        };
                        if write_mode && changed {
                            lint_files::replace(path, &original, &canonical)?;
                            cache.replace_source(source_canon, &canonical);
                        }
                        if write_mode
                            && formatted
                            && file_rem_lints > 0
                            && let Some((rem, items, human)) = fix_pass::scan_unfixed(
                                &mut cache,
                                path,
                                &canonical,
                                params.as_ref(),
                                &c.rules,
                            )
                        {
                            file_rem_lints = rem;
                            unfixed_items_json = items;
                            file_unfixed = human;
                        }
                        lint_fixes_total += lint_fixes;
                        formatting_changes += usize::from(formatted);
                        remaining_lints += file_rem_lints;
                        lint_items.extend(fixed_items_json);
                        lint_items.extend(unfixed_items_json);
                        unfixed_human.push_str(&file_unfixed);
                        entries.push(FileEntry {
                            path: filename,
                            changed,
                            lint_fixes,
                            formatted,
                            remaining_lints: file_rem_lints,
                            remaining_diagnostics: 0,
                            diff: diff_text,
                        });
                    }
                    Err(ds) => {
                        if !c.json {
                            stages::report(&filename, &ds, after_lint);
                        }
                        let lines = Lines::new(after_lint);
                        for d in &ds {
                            diagnostics.push(diag_json(&filename, d, &lines));
                        }
                        remaining_diagnostics += ds.len();
                        entries.push(FileEntry {
                            path: filename,
                            changed: false,
                            lint_fixes: 0,
                            formatted: false,
                            remaining_lints: 0,
                            remaining_diagnostics: ds.len(),
                            diff: None,
                        });
                    }
                }
            }
            Err(FixInvalid::Source(ds)) => {
                if !c.json {
                    stages::report(&filename, &ds, &original);
                }
                let lines = Lines::new(&original);
                for d in &ds {
                    diagnostics.push(diag_json(&filename, d, &lines));
                }
                remaining_diagnostics += ds.len();
                entries.push(FileEntry {
                    path: filename,
                    changed: false,
                    lint_fixes: 0,
                    formatted: false,
                    remaining_lints: 0,
                    remaining_diagnostics: ds.len(),
                    diff: None,
                });
            }
            Err(FixInvalid::Mir(es)) => {
                for error in &es {
                    let msg = error.to_string();
                    if !c.json {
                        warn!("{filename}: R-MIR: {msg}");
                    }
                    diagnostics.push(mir_diag_json(&filename, &msg));
                }
                remaining_diagnostics += es.len();
                entries.push(FileEntry {
                    path: filename,
                    changed: false,
                    lint_fixes: 0,
                    formatted: false,
                    remaining_lints: 0,
                    remaining_diagnostics: es.len(),
                    diff: None,
                });
            }
        }
    }

    let files_changed = entries.iter().filter(|e| e.changed).count();
    let ok =
        remaining_diagnostics == 0 && remaining_lints == 0 && (write_mode || files_changed == 0);

    if c.json {
        let summary = FixSummary {
            files_scanned: inputs.len(),
            lint_fixes_total,
            formatting_changes,
            remaining_lints,
            remaining_diagnostics,
        };
        let out = render_json(mode, ok, &summary, &entries, &lint_items, &diagnostics);
        stages::say(&out)?;
    } else if c.diff {
        stages::say(&diffs)?;
        if !unfixed_human.is_empty() {
            eprint!("{unfixed_human}");
        }
    } else {
        if c.check {
            for e in entries.iter().filter(|e| e.changed) {
                stages::say(&format!("{}\n", e.path))?;
            }
        }
        if !unfixed_human.is_empty() {
            stages::say(&unfixed_human)?;
        }
        if c.check {
            stages::say(&format!(
                "{} files scanned, {} files would change, {} lint fixes pending, {} formatting changes, {} remaining lints, {} remaining diagnostics\n",
                inputs.len(),
                files_changed,
                lint_fixes_total,
                formatting_changes,
                remaining_lints,
                remaining_diagnostics,
            ))?;
        } else {
            stages::say(&format!(
                "{} files scanned, {} files changed, {} lint fixes applied, {} formatting changes, {} remaining lints, {} remaining diagnostics\n",
                inputs.len(),
                files_changed,
                lint_fixes_total,
                formatting_changes,
                remaining_lints,
                remaining_diagnostics,
            ))?;
        }
    }

    Ok(if ok { Exit::Ok } else { Exit::Diagnostics })
}
