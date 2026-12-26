use super::FileResult;
use crate::args_test::TestCmd;
use crate::test_runner_json::human;

pub(super) fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\t' => out.push_str("&#9;"),
            '\n' => out.push_str("&#10;"),
            '\r' => out.push_str("&#13;"),
            c if c < ' ' || matches!(c, '\u{fffe}' | '\u{ffff}') => out.push('\u{fffd}'),
            c => out.push(c),
        }
    }
    out
}

struct Case {
    name: String,
    skipped: Option<&'static str>,
    failure: Option<(String, String)>,
}

fn case(c: &TestCmd, f: &FileResult) -> Case {
    if f.skipped {
        return Case {
            name: f.path.clone(),
            skipped: Some("unchanged (cached PASS)"),
            failure: None,
        };
    }
    let failure = (!f.passed()).then(|| {
        let message = f.errors.first().map_or("failed", String::as_str);
        let first = message.lines().next().unwrap_or("failed").to_owned();
        (first, human(c, f))
    });
    Case {
        name: f.path.clone(),
        skipped: (f.library && failure.is_none()).then_some("library (no main)"),
        failure,
    }
}

pub(super) fn report(c: &TestCmd, files: &[FileResult], errors: &[String]) -> String {
    let mut cases: Vec<Case> = files.iter().map(|f| case(c, f)).collect();
    cases.extend(errors.iter().map(|e| Case {
        name: "discovery".into(),
        skipped: None,
        failure: Some((e.lines().next().unwrap_or("").to_owned(), e.clone())),
    }));
    let tests = cases.len();
    let failures = cases.iter().filter(|c| c.failure.is_some()).count();
    let skipped = cases.iter().filter(|c| c.skipped.is_some()).count();
    let counts =
        format!("tests=\"{tests}\" failures=\"{failures}\" errors=\"0\" skipped=\"{skipped}\"");
    let mut out = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<testsuites name=\"recant test\" {counts}>\n  <testsuite name=\"recant test\" {counts}>\n"
    );
    for case in &cases {
        out += &format!(
            "    <testcase classname=\"recant.test.{}\" name=\"{}\">",
            c.engine.name(),
            escape(&case.name)
        );
        if let Some(reason) = case.skipped {
            out += &format!("<skipped message=\"{}\"/>", escape(reason));
        }
        if let Some((message, body)) = &case.failure {
            out += &format!(
                "<failure message=\"{}\">{}</failure>",
                escape(message),
                escape(body)
            );
        }
        out += "</testcase>\n";
    }
    out + "  </testsuite>\n</testsuites>\n"
}
