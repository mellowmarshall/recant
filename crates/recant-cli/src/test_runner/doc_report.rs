#![doc = "Reports of `recant test --doc`: recant.test.doc.v1 and recant.test.doc.list.v1 JSON, human rows, JUnit XML and SARIF 2.1.0, one entry per doc-test."]

use super::doc::Ran;
use super::junit::escape;
use crate::args_test::{TestCmd, TestFormat};
use crate::doc_test::{DocTest, Outcome};
use crate::sarif;
use crate::test_runner_json::messages;
use recant_syntax::render::string;

fn modifiers(t: &DocTest) -> String {
    let words: Vec<String> = t.modifiers.iter().map(|m| string(m)).collect();
    format!("[{}]", words.join(","))
}

fn tags(t: &DocTest) -> String {
    if t.modifiers.is_empty() {
        String::new()
    } else {
        format!("  [{}]", t.modifiers.join(", "))
    }
}

fn head(t: &DocTest) -> String {
    format!(
        "{{\"file\":{},\"line\":{},\"item\":{},\"modifiers\":{}",
        string(&t.file),
        t.line,
        string(&t.item),
        modifiers(t)
    )
}

/// The `--list` report: each doc-test without running it.
pub(super) fn list(c: &TestCmd, files: usize, tests: &[DocTest], errors: &[String]) -> String {
    let total = tests.len();
    if c.format == TestFormat::Json {
        let ok = errors.is_empty() && tests.iter().all(|t| !t.unclosed);
        let rows: Vec<String> = tests
            .iter()
            .map(|t| format!("{},\"unclosed\":{}}}", head(t), t.unclosed))
            .collect();
        return format!(
            "{{\"schema\":\"recant.test.doc.list.v1\",\"doc\":true,\"passed\":{ok},\"files_total\":{files},\"doctests_total\":{total},\"doctests\":[{}],\"errors\":[{}]}}\n",
            rows.join(","),
            messages(errors)
        );
    }
    let mut out = String::new();
    for t in tests {
        let unclosed = if t.unclosed { "  (unclosed)" } else { "" };
        out += &format!("{}:{}  {}{}{unclosed}\n", t.file, t.line, t.item, tags(t));
    }
    for e in errors {
        out += &format!("FAIL {e}\n");
    }
    out + &format!("{files} files, {total} doc-tests\n")
}

fn status(o: &Outcome) -> (&'static str, Option<&str>) {
    match o {
        Outcome::Passed => ("passed", None),
        Outcome::Ignored => ("ignored", None),
        Outcome::Failed(reason) => ("failed", Some(reason)),
    }
}

struct Totals {
    passed: usize,
    failed: usize,
    ignored: usize,
}

fn totals(ran: &[Ran]) -> Totals {
    let count = |s| ran.iter().filter(|r| status(&r.outcome).0 == s).count();
    Totals {
        passed: count("passed"),
        failed: count("failed"),
        ignored: count("ignored"),
    }
}

fn json(c: &TestCmd, files: usize, ran: &[Ran], errors: &[String], passed: bool) -> String {
    let t = totals(ran);
    let rows: Vec<String> = ran
        .iter()
        .map(|r| {
            let (s, reason) = status(&r.outcome);
            let reason = reason.map_or_else(|| "null".into(), string);
            format!("{},\"status\":\"{s}\",\"reason\":{reason}}}", head(&r.test))
        })
        .collect();
    format!(
        "{{\"schema\":\"recant.test.doc.v1\",\"engine\":\"{}\",\"opt\":{},\"doc\":true,\"passed\":{passed},\"files_total\":{files},\"doctests_total\":{},\"doctests_passed\":{},\"doctests_failed\":{},\"doctests_ignored\":{},\"doctests\":[{}],\"errors\":[{}]}}\n",
        c.engine.name(),
        c.opt,
        ran.len(),
        t.passed,
        t.failed,
        t.ignored,
        rows.join(","),
        messages(errors)
    )
}

fn human(files: usize, ran: &[Ran], errors: &[String], passed: bool) -> String {
    let mut out = String::new();
    for r in ran {
        let t = &r.test;
        let (s, reason) = status(&r.outcome);
        let label = match s {
            "passed" => "PASS",
            "ignored" => "IGNORED",
            _ => "FAIL",
        };
        out += &format!("{label} {}:{}  {}{}\n", t.file, t.line, t.item, tags(t));
        if let Some(reason) = reason {
            out += &format!("  {}\n", reason.replace('\n', "\n  "));
        }
    }
    for e in errors {
        out += &format!("FAIL {e}\n");
    }
    let t = totals(ran);
    out + &format!(
        "{}  {files} files, {}/{} doc-tests passed ({} failed, {} ignored)\n",
        if passed { "PASS" } else { "FAIL" },
        t.passed,
        ran.len(),
        t.failed,
        t.ignored
    )
}

fn junit(c: &TestCmd, ran: &[Ran], errors: &[String]) -> String {
    let t = totals(ran);
    let tests = ran.len() + errors.len();
    let counts = format!(
        "tests=\"{tests}\" failures=\"{}\" errors=\"0\" skipped=\"{}\"",
        t.failed + errors.len(),
        t.ignored
    );
    let name = "recant test --doc";
    let mut out = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<testsuites name=\"{name}\" {counts}>\n  <testsuite name=\"{name}\" {counts}>\n"
    );
    let class = format!("recant.doc.{}", c.engine.name());
    let mut case = |id: &str, body: &str| {
        out += &format!(
            "    <testcase classname=\"{class}\" name=\"{}\">{body}</testcase>\n",
            escape(id)
        );
    };
    let failure = |reason: &str| {
        let first = reason.lines().next().unwrap_or("failed");
        format!(
            "<failure message=\"{}\">{}</failure>",
            escape(first),
            escape(reason)
        )
    };
    for r in ran {
        let id = format!("{}:{} {}", r.test.file, r.test.line, r.test.item);
        let body = match &r.outcome {
            Outcome::Passed => String::new(),
            Outcome::Ignored => "<skipped message=\"ignore\"/>".into(),
            Outcome::Failed(reason) => failure(reason),
        };
        case(&id, &body);
    }
    for e in errors {
        case("discovery", &failure(e));
    }
    out + "  </testsuite>\n</testsuites>\n"
}

fn sarif(ran: &[Ran], errors: &[String]) -> String {
    let mut results: Vec<_> = errors
        .iter()
        .map(|e| sarif::test_failure(None, None, None, e.clone()))
        .collect();
    for r in ran {
        if let Outcome::Failed(reason) = &r.outcome {
            results.push(sarif::test_failure(
                Some(&r.test.file),
                Some(r.test.line),
                None,
                format!("doc-test ({}): {reason}", r.test.item),
            ));
        }
    }
    sarif::render(&results)
}

/// The run report in the format `c` selects.
pub(super) fn report(
    c: &TestCmd,
    files: usize,
    ran: &[Ran],
    errors: &[String],
    passed: bool,
) -> String {
    match c.format {
        TestFormat::Json => json(c, files, ran, errors, passed),
        TestFormat::Junit => junit(c, ran, errors),
        TestFormat::Sarif => sarif(ran, errors),
        TestFormat::Human => human(files, ran, errors, passed),
    }
}
