#![doc = "`recant test --doc`: the doc-tests of the selected files, run with the engine of `recant doc --test`."]

use super::doc_report;
use crate::args_test::TestCmd;
use crate::doc_test::{self, DocTest, Options, Outcome};
use crate::exit::Exit;
use crate::stages;
use std::fs;

/// One doc-test and what it gave.
pub(super) struct Ran {
    pub(super) test: DocTest,
    pub(super) outcome: Outcome,
}

/// The declaration a `///` comment at `line` documents, read from the next
/// source line that is not a comment, attribute or blank line.
fn item(src: &str, line: u32, inner: bool) -> String {
    if inner {
        return "module".into();
    }
    let decl = src
        .lines()
        .skip(usize::try_from(line).unwrap_or(usize::MAX))
        .map(str::trim)
        .find(|l| !(l.is_empty() || l.starts_with("//") || l.starts_with("#[")));
    let Some(decl) = decl else {
        return "module".into();
    };
    let end = decl
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == ' '))
        .unwrap_or(decl.len());
    let words: Vec<&str> = decl[..end].split_whitespace().collect();
    match words.split_last() {
        None => "module".into(),
        Some((name, [])) => format!("global {name}"),
        Some((name, kind)) => format!("{} {name}", kind.join(" ")),
    }
}

pub(super) fn command(
    c: &TestCmd,
    paths: &[String],
    mut errors: Vec<String>,
) -> Result<Exit, Exit> {
    let mut tests = Vec::new();
    for path in paths {
        match fs::read_to_string(path) {
            Ok(src) => tests.extend(doc_test::discover(path, &src, &|l, i| item(&src, l, i))),
            Err(e) => errors.push(format!("{path}: {e}")),
        }
    }
    let ok = errors.is_empty();
    if c.list {
        let report = doc_report::list(c, paths.len(), &tests, &errors);
        stages::say(&report)?;
        let unclosed = tests.iter().any(|t| t.unclosed);
        return Ok(if ok && !unclosed {
            Exit::Ok
        } else {
            Exit::Diagnostics
        });
    }
    let o = Options {
        engine: c.engine,
        opt: c.opt,
        zero_burn: c.zero_burn,
    };
    let mut ran = Vec::new();
    for test in tests {
        let outcome = doc_test::run_one(&test, o);
        let stop = c.fail_fast && matches!(outcome, Outcome::Failed(_));
        ran.push(Ran { test, outcome });
        if stop {
            break;
        }
    }
    let passed = ok && !ran.iter().any(|r| matches!(r.outcome, Outcome::Failed(_)));
    stages::say(&doc_report::report(c, paths.len(), &ran, &errors, passed))?;
    Ok(if passed { Exit::Ok } else { Exit::Diagnostics })
}
