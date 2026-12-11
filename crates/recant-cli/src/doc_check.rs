//! `recant doc --check`, `--deny-missing-docs` and `--test`: broken
//! intra-doc links, doc coverage of modules and items, and doc-test results
//! in one human or JSON report.

use crate::doc::{Args, DocSet, ModuleDoc};
use crate::doc_links::{Kind, Linker, comment_lines, links};
use crate::doc_test::{self, Report};
use crate::exit::Exit;
use crate::stages;
use recant_syntax::render::string;
use std::fmt::Write;

struct Item<'a> {
    line: u32,
    kind: &'static str,
    name: &'a str,
    documented: bool,
}

fn item<'a>(kind: &'static str, name: &'a str, line: u32, doc: Option<&String>) -> Item<'a> {
    Item {
        line,
        kind,
        name,
        documented: doc.is_some(),
    }
}

/// Every top-level and `impl` item of `m`, in source order.
fn items(m: &ModuleDoc) -> Vec<Item<'_>> {
    let mut out: Vec<Item<'_>> = Vec::new();
    out.extend(
        m.structs
            .iter()
            .map(|x| item("struct", &x.name, x.line, x.doc.as_ref())),
    );
    out.extend(
        m.enums
            .iter()
            .map(|x| item("enum", &x.name, x.line, x.doc.as_ref())),
    );
    out.extend(
        m.aliases
            .iter()
            .map(|x| item("type", &x.name, x.line, x.doc.as_ref())),
    );
    out.extend(
        m.consts
            .iter()
            .map(|x| item("const", &x.name, x.line, x.doc.as_ref())),
    );
    out.extend(
        m.arrays
            .iter()
            .map(|x| item("array", &x.name, x.line, x.doc.as_ref())),
    );
    out.extend(
        m.globals
            .iter()
            .map(|x| item("global", &x.name, x.line, x.doc.as_ref())),
    );
    out.extend(
        m.const_fns
            .iter()
            .map(|x| item("const fn", &x.name, x.line, x.doc.as_ref())),
    );
    out.extend(
        m.procs
            .iter()
            .map(|x| item("fn", &x.name, x.line, x.doc.as_ref())),
    );
    out.sort_by_key(|i| i.line);
    out
}

/// The item a doc comment at `line` documents: the module for `//!`, else
/// the first item or `const assert` declared after it.
pub(crate) fn owner(m: &ModuleDoc, line: u32, inner: bool) -> String {
    if inner {
        return "module".into();
    }
    items(m)
        .into_iter()
        .map(|i| (i.line, format!("{} {}", i.kind, i.name)))
        .chain(
            m.const_asserts
                .iter()
                .map(|a| (a.line, "const assert".to_owned())),
        )
        .filter(|(at, _)| *at > line)
        .min_by_key(|(at, _)| *at)
        .map_or_else(|| "module".into(), |(_, name)| name)
}

struct Problem {
    file: String,
    line: u32,
    item: String,
    detail: String,
}

#[derive(Default)]
struct Check {
    links: usize,
    broken: Vec<Problem>,
    total: usize,
    missing: Vec<Problem>,
}

fn check(set: &DocSet) -> Check {
    let mut c = Check::default();
    for m in &set.modules {
        let lk = Linker::new(set, m);
        for d in comment_lines(&m.source)
            .iter()
            .filter(|d| d.kind == Kind::Text)
        {
            for link in links(d.text) {
                c.links += 1;
                if lk.resolve(link.target).is_none() {
                    c.broken.push(Problem {
                        file: m.file.clone(),
                        line: d.line,
                        item: owner(m, d.line, d.inner),
                        detail: link.target.to_owned(),
                    });
                }
            }
        }
        c.total += 1;
        if m.doc.is_none() {
            c.missing.push(Problem {
                file: m.file.clone(),
                line: 1,
                item: "module".into(),
                detail: m.path.clone(),
            });
        }
        for i in items(m) {
            c.total += 1;
            if !i.documented {
                c.missing.push(Problem {
                    file: m.file.clone(),
                    line: i.line,
                    item: i.kind.into(),
                    detail: i.name.into(),
                });
            }
        }
    }
    c
}

fn percent(c: &Check) -> f64 {
    let documented = c.total - c.missing.len();
    if c.total == 0 {
        100.0
    } else {
        documented as f64 * 100.0 / c.total as f64
    }
}

fn human(c: Option<&Check>, t: Option<&Report>, deny: bool, passed: bool) -> String {
    let mut o = String::new();
    if let Some(c) = c {
        let _ = writeln!(
            o,
            "doc links: {} checked, {} broken",
            c.links,
            c.broken.len()
        );
        for p in &c.broken {
            let _ = writeln!(
                o,
                "  broken link {}:{} ({}): `{}`",
                p.file, p.line, p.item, p.detail
            );
        }
        let _ = writeln!(
            o,
            "doc coverage: {}/{} documented ({:.1}%)",
            c.total - c.missing.len(),
            c.total,
            percent(c)
        );
        let label = if deny { "missing docs" } else { "undocumented" };
        for p in &c.missing {
            let _ = writeln!(o, "  {label} {}:{} {} {}", p.file, p.line, p.item, p.detail);
        }
    }
    if let Some(t) = t {
        let _ = writeln!(
            o,
            "{} doc-tests: {} passed, {} failed, {} ignored",
            t.total,
            t.passed,
            t.failures.len(),
            t.ignored
        );
        for f in &t.failures {
            let reason = f.reason.replace('\n', "\n    ");
            let _ = writeln!(o, "  FAILED {}:{} ({}): {reason}", f.file, f.line, f.item);
        }
    }
    let _ = writeln!(o, "doc check: {}", if passed { "ok" } else { "FAILED" });
    o
}

fn problems(ps: &[Problem], item: &str, detail: &str) -> String {
    ps.iter()
        .map(|p| {
            format!(
                "{{\"file\":{},\"line\":{},\"{item}\":{},\"{detail}\":{}}}",
                string(&p.file),
                p.line,
                string(&p.item),
                string(&p.detail)
            )
        })
        .collect::<Vec<_>>()
        .join(",")
}

fn json(c: Option<&Check>, t: Option<&Report>, passed: bool) -> String {
    let check = c.map_or_else(
        || "null".into(),
        |c| {
            format!(
                "{{\"links\":{{\"checked\":{},\"broken\":[{}]}},\"coverage\":{{\"documented\":{},\"total\":{},\"percent\":{:.1},\"missing\":[{}]}}}}",
                c.links,
                problems(&c.broken, "item", "target"),
                c.total - c.missing.len(),
                c.total,
                percent(c),
                problems(&c.missing, "kind", "name")
            )
        },
    );
    let tests = t.map_or_else(
        || "null".into(),
        |t| {
            let failures: Vec<String> = t
                .failures
                .iter()
                .map(|f| {
                    format!(
                        "{{\"file\":{},\"line\":{},\"item\":{},\"reason\":{}}}",
                        string(&f.file),
                        f.line,
                        string(&f.item),
                        string(&f.reason)
                    )
                })
                .collect();
            format!(
                "{{\"total\":{},\"passed\":{},\"failed\":{},\"ignored\":{},\"failures\":[{}]}}",
                t.total,
                t.passed,
                t.failures.len(),
                t.ignored,
                failures.join(",")
            )
        },
    );
    format!("{{\"passed\":{passed},\"check\":{check},\"doctests\":{tests}}}\n")
}

/// Run the requested checks over `set` and print one report.
pub(crate) fn command(
    args: &Args,
    set: &DocSet,
    cache: &mut crate::doc_cache::DocCache,
) -> Result<Exit, Exit> {
    let c = args.check.then(|| check(set));
    let o = doc_test::Options {
        engine: args.engine,
        opt: args.opt,
        zero_burn: args.zero_burn,
    };
    let t = args.test.then(|| doc_test::run(set, o, cache));
    let passed = c
        .as_ref()
        .is_none_or(|c| c.broken.is_empty() && (!args.deny_missing || c.missing.is_empty()))
        && t.as_ref().is_none_or(|t| t.failures.is_empty());
    let text = if args.json {
        json(c.as_ref(), t.as_ref(), passed)
    } else {
        human(c.as_ref(), t.as_ref(), args.deny_missing, passed)
    };
    stages::say(&text)?;
    Ok(if passed { Exit::Ok } else { Exit::Diagnostics })
}
