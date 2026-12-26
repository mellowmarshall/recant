//! Doc-tests: fenced `recant` / `rc` blocks of `//!` and `///` comments,
//! checked as programs beside their module and run on the selected engines.
//! `recant doc --test` and `recant test --doc` share this engine.

use crate::args_test::{Engines, TestCmd, TestFormat};
use crate::doc::DocSet;
use crate::doc_check::owner;
use crate::doc_links::{Kind, comment_lines, opener};
use crate::test_runner::{FileResult, test_source_at};
use recant_ast::diag::CODES;
use recant_syntax::manifest::Manifest;
use std::path::PathBuf;

/// The reason an unclosed `recant` / `rc` fence fails.
pub(crate) const UNCLOSED: &str = "unclosed fenced doc-test block";

/// A doc-test that did not pass.
pub(crate) struct Failure {
    pub(crate) file: String,
    pub(crate) line: u32,
    pub(crate) item: String,
    pub(crate) reason: String,
}

/// The doc-test totals of a [`DocSet`].
#[derive(Default)]
pub(crate) struct Report {
    pub(crate) total: usize,
    pub(crate) passed: usize,
    pub(crate) ignored: usize,
    pub(crate) failures: Vec<Failure>,
}

/// One `recant` / `rc` fenced block of a source file.
pub(crate) struct DocTest {
    pub(crate) file: String,
    pub(crate) parse_path: PathBuf,
    pub(crate) manifest: Option<Option<Manifest>>,
    pub(crate) line: u32,
    pub(crate) item: String,
    pub(crate) modifiers: Vec<String>,
    pub(crate) body: String,
    pub(crate) unclosed: bool,
}

impl DocTest {
    fn has(&self, modifier: &str) -> bool {
        self.modifiers.iter().any(|m| m == modifier)
    }
}

/// How doc-tests run.
#[derive(Clone, Copy)]
pub(crate) struct Options {
    pub(crate) engine: Engines,
    pub(crate) opt: bool,
    pub(crate) zero_burn: bool,
}

/// What one doc-test gave.
pub(crate) enum Outcome {
    Passed,
    Ignored,
    Failed(String),
}

fn modifiers(info: &str) -> Option<Vec<String>> {
    let mut words: Vec<String> = Vec::new();
    let mut word = String::new();
    let mut depth = 0usize;
    for c in info.chars() {
        match c {
            ',' | ' ' | '\t' if depth == 0 => {
                if !word.is_empty() {
                    words.push(std::mem::take(&mut word));
                }
                continue;
            }
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            _ => {}
        }
        word.push(c);
    }
    if !word.is_empty() {
        words.push(word);
    }
    let mut words = words.into_iter();
    matches!(words.next().as_deref(), Some("recant" | "rc")).then(|| words.collect())
}

/// The diagnostic codes a `compile_fail` doc-test requires: `None` without
/// `compile_fail`, an empty list for bare `compile_fail` (any failure). The
/// modifiers are checked in source order; the first unknown or malformed one
/// is the error.
fn expected_codes(t: &DocTest) -> Result<Option<Vec<String>>, String> {
    let mut found = false;
    let mut codes: Vec<String> = Vec::new();
    for m in &t.modifiers {
        if matches!(m.as_str(), "ignore" | "no_run" | "zero_burn") {
            continue;
        }
        if !m.starts_with("compile_fail") {
            return Err(format!(
                "unknown doc-test modifier `{m}`: expected `ignore`, `no_run`, `zero_burn`, `compile_fail`, or `compile_fail(CODE, ...)`"
            ));
        }
        found = true;
        if m == "compile_fail" {
            continue;
        }
        let malformed = || {
            format!(
                "malformed doc-test modifier `{m}`: write `compile_fail` or `compile_fail(CODE, ...)`"
            )
        };
        let inner = m
            .strip_prefix("compile_fail(")
            .and_then(|r| r.strip_suffix(')'))
            .filter(|r| !r.contains(['(', ')']))
            .ok_or_else(malformed)?;
        for code in inner.split(',').map(str::trim) {
            if code.is_empty() {
                return Err(malformed());
            }
            if !CODES.iter().any(|i| i.code.id() == code) {
                return Err(format!("unknown diagnostic code `{code}` in `{m}`"));
            }
            if !codes.iter().any(|c| c == code) {
                codes.push(code.to_owned());
            }
        }
    }
    Ok(found.then_some(codes))
}

/// The codes of the `LINE:COL: R-XXX-NNN name: message` lines of `text`.
fn emitted_codes(text: &str) -> Vec<&str> {
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let mut out = Vec::new();
    for l in text.lines() {
        let Some((pos, rest)) = l.split_once(": ") else {
            continue;
        };
        let Some((line, col)) = pos.split_once(':') else {
            continue;
        };
        if digits(line)
            && digits(col)
            && let Some(code) = rest.split(' ').next().filter(|c| c.starts_with("R-"))
            && !out.contains(&code)
        {
            out.push(code);
        }
    }
    out
}

/// The doc-tests of `src` (the text of `file`), in source order, without
/// running them; `item` names the item a doc line at `line` documents.
pub(crate) fn discover(file: &str, src: &str, item: &dyn Fn(u32, bool) -> String) -> Vec<DocTest> {
    let mut out: Vec<DocTest> = Vec::new();
    let mut cur: Option<(u32, Option<usize>)> = None;
    for d in comment_lines(src) {
        if cur.is_some_and(|(block, _)| block != d.block) {
            cur.take();
        }
        match d.kind {
            Kind::Open => {
                let info = opener(d.text).map_or("", |(_, _, info)| info);
                let at = modifiers(info).map(|modifiers| {
                    out.push(DocTest {
                        file: file.to_owned(),
                        parse_path: PathBuf::from(file),
                        manifest: None,
                        line: d.line,
                        item: item(d.line, d.inner),
                        modifiers,
                        body: String::new(),
                        unclosed: true,
                    });
                    out.len() - 1
                });
                cur = Some((d.block, at));
            }
            Kind::Body => {
                if let Some(t) = cur.and_then(|(_, at)| at).and_then(|at| out.get_mut(at)) {
                    t.body.push_str(d.text);
                    t.body.push('\n');
                }
            }
            Kind::Close => {
                if let Some(t) = cur
                    .take()
                    .and_then(|(_, at)| at)
                    .and_then(|at| out.get_mut(at))
                {
                    t.unclosed = false;
                }
            }
            Kind::Text | Kind::Indented => {}
        }
    }
    out
}

fn command(o: Options) -> TestCmd {
    TestCmd {
        paths: Vec::new(),
        stdin: false,
        stdin_filepath: None,
        engine: o.engine,
        filter: None,
        opt: o.opt,
        prove: false,
        budgets: None,
        params: None,
        list: false,
        fail_fast: false,
        doc: false,
        zero_burn: o.zero_burn,
        affected: false,
        fast: false,
        no_cache: true,
        trace_phases: false,
        format: TestFormat::Human,
    }
}

/// Check and run one doc-test. `ignore` skips it; `no_run` checks it and
/// runs no `// run:` line; `zero_burn` requires its R-MIR to hold no `burn`
/// or `unburn` instruction, as `--zero-burn` does for every block;
/// `compile_fail` requires the check to fail and `compile_fail(CODE, ...)`
/// requires it to report every listed code. A block that is not ignored fails
/// on an unknown modifier, and on `compile_fail` combined with `zero_burn`.
pub(crate) fn run_one(
    t: &DocTest,
    o: Options,
    cache: Option<&mut crate::doc_cache::DocCache>,
) -> Outcome {
    if t.unclosed {
        return Outcome::Failed(UNCLOSED.into());
    }
    if t.has("ignore") {
        return Outcome::Ignored;
    }
    let expected = match expected_codes(t) {
        Ok(expected) => expected,
        Err(reason) => return Outcome::Failed(reason),
    };
    if expected.is_some() && t.has("zero_burn") {
        return Outcome::Failed(
            "conflicting doc-test modifiers: `compile_fail` cannot be combined with `zero_burn`"
                .into(),
        );
    }
    let o = Options {
        zero_burn: o.zero_burn || t.has("zero_burn"),
        ..o
    };
    let body = if t.has("no_run") || expected.is_some() {
        t.body
            .lines()
            .flat_map(|l| {
                [
                    if l.trim_start().starts_with("// run:") {
                        ""
                    } else {
                        l
                    },
                    "\n",
                ]
            })
            .collect::<String>()
    } else {
        t.body.clone()
    };
    let mut file = FileResult {
        path: t.file.clone(),
        ..FileResult::default()
    };
    let result = test_source_at(
        &command(o),
        &mut file,
        &t.parse_path,
        t.manifest.as_ref(),
        cache,
        body,
        None,
    );
    let reason = match expected {
        Some(codes) if codes.is_empty() => file
            .check_ok
            .then(|| "a compile_fail block checked without error".to_owned()),
        Some(codes) if file.check_ok => Some(format!(
            "a `compile_fail({})` block checked without error",
            codes.join(", ")
        )),
        Some(codes) => {
            let text = result.err().map(|(e, _)| e).unwrap_or_default();
            let got = emitted_codes(&text);
            let missing: Vec<&str> = codes
                .iter()
                .map(String::as_str)
                .filter(|c| !got.contains(c))
                .collect();
            (!missing.is_empty()).then(|| {
                let got = if got.is_empty() {
                    "no diagnostic code".to_owned()
                } else {
                    got.join(", ")
                };
                format!(
                    "compile_fail expected {} but the check reported {got}:\n{text}",
                    missing.join(", ")
                )
            })
        }
        None => match result {
            Err((e, _)) => Some(e),
            Ok(()) if file.errors.is_empty() => None,
            Ok(()) => Some(file.errors.join("; ")),
        },
    };
    reason.map_or(Outcome::Passed, Outcome::Failed)
}

/// Run every doc-test of `set` with the options `o`. A block is checked as the
/// text of its module's own path, so relative imports resolve beside the module.
pub(crate) fn run(set: &DocSet, o: Options, cache: &mut crate::doc_cache::DocCache) -> Report {
    let mut report = Report::default();
    for m in &set.modules {
        let item = |line, inner| owner(m, line, inner);
        for mut t in discover(&m.file, &m.source, &item) {
            t.parse_path = m.parse_path.clone();
            t.manifest = m.manifest.clone();
            report.total += 1;
            match run_one(&t, o, Some(cache)) {
                Outcome::Passed => report.passed += 1,
                Outcome::Ignored => report.ignored += 1,
                Outcome::Failed(reason) => report.failures.push(Failure {
                    file: t.file,
                    line: t.line,
                    item: t.item,
                    reason,
                }),
            }
        }
    }
    report
}
