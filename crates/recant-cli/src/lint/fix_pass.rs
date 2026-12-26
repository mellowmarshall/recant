#![doc = "Single-file lint-fix bridge consumed by `recant fix`."]

use super::{Checked, Invalid, Rule, cache::LintCache, fix, idle, render};
use crate::args_lint::LintCmd;
use crate::exit::Exit;
use recant_ast::diag::Diagnostic;
use recant_mir::wf;
use std::path::Path;

pub(crate) struct FixPass {
    pub(crate) fixed_src: Option<String>,
    pub(crate) lint_fixes: usize,
    pub(crate) remaining_lints: usize,
    pub(crate) fixed_items_json: Vec<String>,
    pub(crate) unfixed_items_json: Vec<String>,
    pub(crate) unfixed_human: String,
}

pub(crate) enum FixInvalid {
    Source(Vec<Diagnostic>),
    Mir(Vec<wf::WfError>),
}

pub(crate) fn new_cache() -> LintCache {
    LintCache::default()
}

pub(crate) fn idle_params(path: Option<&str>) -> Result<Option<idle::Price>, Exit> {
    idle::params(path)
}

pub(crate) fn fix_one(
    cache: &mut LintCache,
    path: &Path,
    original: &str,
    params: Option<&idle::Price>,
    rules: &[Rule],
    write_mode: bool,
) -> Result<FixPass, FixInvalid> {
    let checked = match Checked::read_in(path, original, cache, true) {
        Ok(checked) => checked,
        Err(Invalid::Source(ds, _)) => return Err(FixInvalid::Source(ds)),
        Err(Invalid::Mir(es, _)) => return Err(FixInvalid::Mir(es)),
    };
    let options = LintCmd {
        paths: Vec::new(),
        fix: true,
        diff: false,
        format: crate::sarif::OutputFormat::Json,
        rules: rules.to_vec(),
        params: None,
        no_cache: true,
        stdin: false,
        stdin_filepath: None,
    };
    let mut report = render::Report::default();
    let fixed_src = fix::lint(path, original, checked, params, &options, &mut report);
    let lint_fixes = report.fixed_count();
    let remaining_lints = report.remaining();
    let (fixed_items_json, unfixed_items_json, unfixed_human) = report.items_split(write_mode);
    Ok(FixPass {
        fixed_src,
        lint_fixes,
        remaining_lints,
        fixed_items_json,
        unfixed_items_json,
        unfixed_human,
    })
}

pub(crate) fn scan_unfixed(
    cache: &mut LintCache,
    path: &Path,
    src: &str,
    params: Option<&idle::Price>,
    rules: &[Rule],
) -> Option<(usize, Vec<String>, String)> {
    let checked = Checked::read_in(path, src, cache, false).ok()?;
    let options = LintCmd {
        paths: Vec::new(),
        fix: false,
        diff: false,
        format: crate::sarif::OutputFormat::Json,
        rules: rules.to_vec(),
        params: None,
        no_cache: true,
        stdin: false,
        stdin_filepath: None,
    };
    let mut report = render::Report::default();
    fix::lint(path, src, checked, params, &options, &mut report);
    let remaining = report.remaining();
    let (_, unfixed_items_json, unfixed_human) = report.items_split(false);
    Some((remaining, unfixed_items_json, unfixed_human))
}
