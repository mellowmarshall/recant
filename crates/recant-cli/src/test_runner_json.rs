#![doc = "recant.test.v1 reports the selected engine, suite verdict, file and vector totals, file results and discovery errors. Each file reports its path, kind, static verdict, executed vector counts, errors, and optional check --json proof and budget objects. A static failure prevents vector execution."]

use crate::args_test::TestCmd;
use crate::check_gate::budgets_json;
use crate::check_prove::Proofs;
use crate::test_runner::FileResult;
use recant_syntax::render::string;

pub(crate) fn messages(errors: &[String]) -> String {
    errors
        .iter()
        .map(|s| string(s))
        .collect::<Vec<_>>()
        .join(",")
}

pub(crate) fn file_json_inner(f: &FileResult, include_skipped: bool) -> String {
    if !include_skipped && let Some(cached) = &f.cached {
        return cached.json.clone();
    }
    let kind = if f.library { "library" } else { "program" };
    let proofs = f
        .proofs
        .as_ref()
        .map_or_else(|| "null".into(), Proofs::json);
    let budgets = f
        .budgets
        .as_ref()
        .map_or_else(|| "null".into(), budgets_json);
    let skipped = if include_skipped {
        format!(",\"skipped\":{}", f.skipped)
    } else {
        String::new()
    };
    format!(
        "{{\"path\":{},\"kind\":\"{kind}\",\"passed\":{}{skipped},\"check_ok\":{},\"vectors_total\":{},\"vectors_passed\":{},\"vectors_failed\":{},\"errors\":[{}],\"proofs\":{proofs},\"budgets\":{budgets}}}",
        string(&f.path),
        f.passed(),
        f.check_ok,
        f.vectors_total,
        f.vectors_passed,
        f.vectors_total - f.vectors_passed,
        messages(&f.errors)
    )
}

fn status(ok: bool) -> &'static str {
    if ok { "PASS" } else { "FAIL" }
}

pub(crate) fn human(c: &TestCmd, f: &FileResult) -> String {
    if f.skipped {
        return format!("SKIP {}  cached (unchanged)\n", f.path);
    }
    if let Some(cached) = &f.cached {
        return cached.human.clone();
    }
    let mut row = format!(
        "{} {}  {}/{} vectors",
        status(f.passed()),
        f.path,
        f.vectors_passed,
        f.vectors_total
    );
    if f.library {
        row += "  library";
    }
    if c.prove && !c.fast {
        let proof = f.proofs.as_ref().map_or("not run", |p| status(p.ok()));
        row += &format!("  proof {proof}");
    }
    if c.budgets.is_some() || f.budgets.is_some() {
        let budget = match &f.budgets {
            None => "not run",
            Some(b) if b.entries.is_empty() => "no entries",
            Some(b) => status(b.refusals.is_empty()),
        };
        row += &format!("  budget {budget}");
    }
    row.push('\n');
    for e in &f.errors {
        row += &format!("  {e}\n");
    }
    if let Some(p) = &f.proofs {
        if let Some(e) = &p.error {
            row += &format!("  {e}\n");
        }
        for r in p.results.iter().filter(|r| r.outcome != "proved") {
            row += &format!("  {}\n", r.human());
        }
    }
    if let Some(b) = &f.budgets {
        for n in &b.refusals {
            row += &format!("  {}\n", n.human());
        }
    }
    row
}

pub(crate) fn report(c: &TestCmd, files: &[FileResult], errors: &[String], passed: bool) -> String {
    let files_total = files.len();
    let files_skipped = files.iter().filter(|f| f.skipped).count();
    let files_run = files_total - files_skipped;
    let files_passed = files.iter().filter(|f| f.passed()).count();
    let files_failed = files_total - files_passed;
    let vectors_total: usize = files.iter().map(|f| f.vectors_total).sum();
    let vectors_passed: usize = files.iter().map(|f| f.vectors_passed).sum();
    let vectors_failed = vectors_total - vectors_passed;
    if c.format == crate::args_test::TestFormat::Json {
        let rows = files
            .iter()
            .map(|f| file_json_inner(f, c.affected))
            .collect::<Vec<_>>()
            .join(",");
        let affected_fields = if c.affected {
            format!(
                ",\"affected\":true,\"files_run\":{files_run},\"files_skipped\":{files_skipped}"
            )
        } else {
            String::new()
        };
        return format!(
            "{{\"schema\":\"recant.test.v1\",\"engine\":\"{}\",\"passed\":{passed}{affected_fields},\"files_total\":{files_total},\"files_passed\":{files_passed},\"files_failed\":{files_failed},\"vectors_total\":{vectors_total},\"vectors_passed\":{vectors_passed},\"vectors_failed\":{vectors_failed},\"files\":[{rows}],\"errors\":[{}]}}\n",
            c.engine.name(),
            messages(errors)
        );
    }
    let mut out: String = files.iter().map(|f| human(c, f)).collect();
    for e in errors {
        out += &format!("FAIL {e}\n");
    }
    if c.affected {
        out += &format!(
            "{}  {files_total} files ({files_run} run, {files_skipped} skipped, {files_failed} failed), {vectors_passed}/{vectors_total} vectors passed ({vectors_failed} failed)\n",
            status(passed)
        );
    } else {
        out += &format!(
            "{}  {files_total} files ({files_failed} failed), {vectors_passed}/{vectors_total} vectors passed ({vectors_failed} failed)\n",
            status(passed)
        );
    }
    out
}
