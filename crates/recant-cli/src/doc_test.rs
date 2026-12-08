//! `recant doc --test`: fenced `recant` / `rc` blocks of `//!` and `///`
//! comments, checked as programs beside their module and run on R-MIR.

use crate::args_test::{Engines, TestCmd, TestFormat};
use crate::doc::DocSet;
use crate::doc_check::owner;
use crate::doc_links::comment_lines;
use crate::test_runner::{FileResult, test_source};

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

struct Block {
    line: u32,
    inner: bool,
    info: String,
    body: String,
}

fn blocks(src: &str) -> Vec<Block> {
    let mut out = Vec::new();
    let mut cur: Option<(u32, Block)> = None;
    for d in comment_lines(src) {
        let marker = d.text.trim_start().strip_prefix("```");
        if cur.as_ref().is_some_and(|(b, _)| *b == d.block) {
            if marker.is_some() {
                out.extend(cur.take().map(|(_, block)| block));
            } else if let Some((_, block)) = cur.as_mut() {
                block.body.push_str(d.text);
                block.body.push('\n');
            }
            continue;
        }
        cur = marker.map(|info| {
            (
                d.block,
                Block {
                    line: d.line,
                    inner: d.inner,
                    info: info.trim().to_owned(),
                    body: String::new(),
                },
            )
        });
    }
    out
}

fn command() -> TestCmd {
    TestCmd {
        paths: Vec::new(),
        engine: Engines::Mir,
        filter: None,
        opt: false,
        prove: false,
        budgets: None,
        params: None,
        list: false,
        fail_fast: false,
        format: TestFormat::Human,
    }
}

/// Run every doc-test of `set`. A block is checked as the text of its
/// module's own path, so relative imports resolve beside the module.
pub(crate) fn run(set: &DocSet) -> Report {
    let cmd = command();
    let mut report = Report::default();
    for m in &set.modules {
        for block in blocks(&m.source) {
            let mut words = block
                .info
                .split([',', ' '])
                .filter(|w| !w.is_empty())
                .peekable();
            if words.next_if(|w| matches!(*w, "recant" | "rc")).is_none() {
                continue;
            }
            let modifiers: Vec<&str> = words.collect();
            report.total += 1;
            if modifiers.contains(&"ignore") {
                report.ignored += 1;
                continue;
            }
            let mut file = FileResult {
                path: m.file.clone(),
                ..FileResult::default()
            };
            let result = test_source(&cmd, &mut file, block.body, None, None);
            let reason = if modifiers.contains(&"compile_fail") {
                file.check_ok
                    .then(|| "a compile_fail block checked without error".to_owned())
            } else {
                match result {
                    Err((e, _)) => Some(e),
                    Ok(()) if file.errors.is_empty() => None,
                    Ok(()) => Some(file.errors.join("; ")),
                }
            };
            match reason {
                None => report.passed += 1,
                Some(reason) => report.failures.push(Failure {
                    file: m.file.clone(),
                    line: block.line,
                    item: owner(m, block.line, block.inner),
                    reason,
                }),
            }
        }
    }
    report
}
