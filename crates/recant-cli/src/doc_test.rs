//! Doc-tests: fenced `recant` / `rc` blocks of `//!` and `///` comments,
//! checked as programs beside their module and run on the selected engines.
//! `recant doc --test` and `recant test --doc` share this engine.

use crate::args_test::{Engines, TestCmd, TestFormat};
use crate::doc::DocSet;
use crate::doc_check::owner;
use crate::doc_links::{Kind, comment_lines, opener};
use crate::test_runner::{FileResult, test_source};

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
    let mut words = info.split([',', ' ', '\t']).filter(|w| !w.is_empty());
    matches!(words.next(), Some("recant" | "rc")).then(|| words.map(str::to_owned).collect())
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
        format: TestFormat::Human,
    }
}

/// Check and run one doc-test. `ignore` skips it; `no_run` checks it and
/// runs no `// run:` line; `compile_fail` requires the check to fail.
pub(crate) fn run_one(t: &DocTest, o: Options) -> Outcome {
    if t.unclosed {
        return Outcome::Failed(UNCLOSED.into());
    }
    if t.has("ignore") {
        return Outcome::Ignored;
    }
    let body = if t.has("no_run") || t.has("compile_fail") {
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
    let result = test_source(&command(o), &mut file, body, None, None);
    let reason = if t.has("compile_fail") {
        file.check_ok
            .then(|| "a compile_fail block checked without error".to_owned())
    } else {
        match result {
            Err((e, _)) => Some(e),
            Ok(()) if file.errors.is_empty() => None,
            Ok(()) => Some(file.errors.join("; ")),
        }
    };
    reason.map_or(Outcome::Passed, Outcome::Failed)
}

/// Run every doc-test of `set` with the options `o`. A block is checked as the
/// text of its module's own path, so relative imports resolve beside the module.
pub(crate) fn run(set: &DocSet, o: Options) -> Report {
    let mut report = Report::default();
    for m in &set.modules {
        let item = |line, inner| owner(m, line, inner);
        for t in discover(&m.file, &m.source, &item) {
            report.total += 1;
            match run_one(&t, o) {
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
