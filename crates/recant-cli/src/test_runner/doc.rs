#![doc = "`recant test --doc`: the doc-tests of the selected files, run with the engine of `recant doc --test`."]

use super::doc_report;
use super::input::{self, TestSource};
use crate::args_test::TestCmd;
use crate::doc_cache::DocCache;
use crate::doc_extract::{cst_span, header_kids, kid, kids, tok_text};
use crate::doc_param::decl_name_ty;
use crate::doc_test::{self, DocTest, Options, Outcome};
use crate::exit::Exit;
use crate::stages;
use recant_ast::span::Lines;
use recant_syntax::engine::Cst;
use recant_syntax::grammar::Rule;
use recant_syntax::lexer::Token;
use recant_syntax::parse::with_concrete;
use std::collections::HashSet;

/// One doc-test and what it gave.
pub(super) struct Ran {
    pub(super) test: DocTest,
    pub(super) outcome: Outcome,
}

/// The items of one file as `(line, rank, label)`, ranked like
/// `doc_check::owner` so that two items on one line pick the same owner.
type Owners = Vec<(u32, u8, String)>;

fn proc_line(tokens: &[Token], lines: &Lines<'_>, p: &Cst) -> u32 {
    let keyword = kids(p, Rule::Attribute).last().map_or(p.start, |a| a.end);
    let byte = tokens
        .get(keyword)
        .map_or_else(|| cst_span(tokens, p).start, |t| t.span.start);
    lines.pos(byte).line
}

fn name(tokens: &[Token], n: &Cst) -> Option<String> {
    kid(n, Rule::Identifier).map(|id| tok_text(tokens, id))
}

fn const_fn(
    tokens: &[Token],
    lines: &Lines<'_>,
    f: &Cst,
    owner: &str,
) -> Option<(u32, u8, String)> {
    let n = name(tokens, f)?;
    kid(f, Rule::ConstBlock)?;
    let line = lines.pos(tokens.get(f.start)?.span.start).line;
    Some((line, 6, format!("const fn {owner}{n}")))
}

fn declaration(tokens: &[Token], lines: &Lines<'_>, d: &Cst) -> Option<(u32, u8, String)> {
    let child = d.kids.first()?;
    let line = lines.pos(cst_span(tokens, d).start).line;
    let has = |r| kid(child, r).is_some();
    Some(match child.rule {
        Rule::ConstDeclaration if has(Rule::ConstArrayValue) || has(Rule::Expression) => {
            (line, 3, format!("const {}", name(tokens, child)?))
        }
        Rule::ConstAssert if has(Rule::Expression) => (line, 8, "const assert".into()),
        Rule::TypeAlias if has(Rule::ModernType) => {
            let at = lines.pos(cst_span(tokens, child).start).line;
            (at, 2, format!("type {}", name(tokens, child)?))
        }
        Rule::StructDefinition if has(Rule::FieldList) => {
            (line, 0, format!("struct {}", name(tokens, child)?))
        }
        Rule::EnumDefinition => (line, 1, format!("enum {}", name(tokens, child)?)),
        Rule::ArrayDeclaration if has(Rule::ConstWord) => {
            (line, 4, format!("array {}", name(tokens, child)?))
        }
        Rule::StructDeclaration | Rule::EnumDeclaration | Rule::VariableDeclaration => {
            let (n, _) = decl_name_ty(tokens, child, &HashSet::new())?;
            (line, 5, format!("global {n}"))
        }
        Rule::ConstFunction => const_fn(tokens, lines, child, "")?,
        _ => return None,
    })
}

fn impl_items(tokens: &[Token], lines: &Lines<'_>, block: &Cst, out: &mut Owners) {
    let owner = name(tokens, block);
    let prefix = owner
        .as_ref()
        .map_or_else(String::new, |o| format!("{o}::"));
    for p in kids(block, Rule::Procedure) {
        let n = name(tokens, p).unwrap_or_default();
        out.push((proc_line(tokens, lines, p), 7, format!("fn {prefix}{n}")));
    }
    if owner.is_none() {
        return;
    }
    for c in kids(block, Rule::ConstDeclaration) {
        let value = kid(c, Rule::ConstArrayValue).or_else(|| kid(c, Rule::Expression));
        if let (Some(n), Some(_), Some(t)) = (name(tokens, c), value, tokens.get(c.start)) {
            out.push((
                lines.pos(t.span.start).line,
                3,
                format!("const {prefix}{n}"),
            ));
        }
    }
    out.extend(
        kids(block, Rule::ConstFunction)
            .into_iter()
            .filter_map(|f| const_fn(tokens, lines, f, &prefix)),
    );
}

/// Every item `recant doc` lists for `src`, read from its CST, or `None`
/// when the file does not parse.
fn owners(src: &str) -> Option<Owners> {
    with_concrete(src, move |tokens, tree| {
        let lines = Lines::new(src);
        let mut out: Owners = header_kids(&tree, Rule::Declaration)
            .into_iter()
            .filter_map(|d| declaration(&tokens, &lines, d))
            .collect();
        out.extend(
            header_kids(&tree, Rule::ConstFunction)
                .into_iter()
                .filter_map(|f| const_fn(&tokens, &lines, f, "")),
        );
        for node in &tree.kids {
            match node.rule {
                Rule::Procedure => {
                    let n = name(&tokens, node).unwrap_or_default();
                    out.push((proc_line(&tokens, &lines, node), 7, format!("fn {n}")));
                }
                Rule::ImplBlock => impl_items(&tokens, &lines, node, &mut out),
                _ => {}
            }
        }
        out.sort_by_key(|(line, rank, _)| (*line, *rank));
        out
    })
    .ok()
}

/// The item a `///` comment at `line` documents, as `doc_check::owner` names it.
fn item(owners: Option<&Owners>, src: &str, line: u32, inner: bool) -> String {
    if inner {
        return "module".into();
    }
    let Some(owners) = owners else {
        return guess(src, line);
    };
    owners
        .iter()
        .find(|(at, _, _)| *at > line)
        .map_or_else(|| "module".into(), |(_, _, label)| label.clone())
}

/// The item keywords a one-word prefix can be, so that any other word is a
/// legacy scalar type such as `u32` in `u32 x`.
const KEYWORDS: [&str; 7] = ["fn", "const", "type", "struct", "enum", "impl", "procedure"];

fn strip_line_comment(line: &str) -> &str {
    let bytes = line.as_bytes();
    let (mut i, mut quoted) = (0, false);
    while i < bytes.len() {
        match bytes[i] {
            b'\\' if quoted => i += 2,
            b'"' => {
                quoted = !quoted;
                i += 1;
            }
            b'/' if !quoted && bytes.get(i + 1) == Some(&b'/') => return line[..i].trim(),
            _ => i += 1,
        }
    }
    line.trim()
}

/// The declaration on the next source line that is not a comment,
/// attribute or blank line, for a file that does not parse.
fn guess(src: &str, line: u32) -> String {
    let mut depth = 0usize;
    let mut decl = None;
    for raw in src
        .lines()
        .skip(usize::try_from(line).unwrap_or(usize::MAX))
    {
        let mut s = strip_line_comment(raw);
        loop {
            if depth > 0 {
                let Some(at) = s.find(['[', ']']) else {
                    s = "";
                    break;
                };
                if s.as_bytes()[at] == b'[' {
                    depth += 1;
                } else {
                    depth -= 1;
                }
                s = s[at + 1..].trim_start();
            } else if let Some(rest) = s.strip_prefix("#[") {
                depth = 1;
                s = rest;
            } else {
                break;
            }
        }
        if !s.is_empty() {
            decl = Some(s);
            break;
        }
    }
    let Some(decl) = decl else {
        return "module".into();
    };
    let decl = decl.strip_prefix("secret ").unwrap_or(decl).trim_start();
    if decl
        .strip_prefix("const assert")
        .is_some_and(|rest| !rest.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_'))
    {
        return "const assert".into();
    }
    let end = decl
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == ' '))
        .unwrap_or(decl.len());
    let words: Vec<&str> = decl[..end].split_whitespace().collect();
    let array = decl[end..].strip_prefix(':').is_some_and(|rest| {
        let ty = rest.trim_start();
        let ty = ty.strip_prefix("secret ").map_or(ty, str::trim_start);
        ty.starts_with('[')
    });
    match words.split_last() {
        None => "module".into(),
        Some((name, [])) if array => format!("array {name}"),
        Some((name, [])) => format!("global {name}"),
        Some((name, ["procedure"])) => format!("fn {name}"),
        Some((name, ["array", ..])) => format!("array {name}"),
        Some((name, ["struct" | "enum", _])) => format!("global {name}"),
        Some((name, [ty])) if !KEYWORDS.contains(ty) => format!("global {name}"),
        Some((name, kind)) => format!("{} {name}", kind.join(" ")),
    }
}

pub(super) fn command(
    c: &TestCmd,
    sources: &[TestSource],
    cache: &mut DocCache,
    mut errors: Vec<String>,
) -> Result<Exit, Exit> {
    if c.list {
        let mut tests = Vec::new();
        for source in sources {
            if let Some(Err(err)) = &source.manifest {
                errors.push(format!("{}: {err}", source.label));
                continue;
            }
            match input::load_source(source, cache)? {
                Ok(src) => {
                    let owners = owners(&src);
                    let item = |l, i| item(owners.as_ref(), &src, l, i);
                    tests.extend(doc_test::discover(&source.label, &src, &item));
                }
                Err(msg) => errors.push(msg),
            }
        }
        let ok = errors.is_empty();
        let report = doc_report::list(c, sources.len(), &tests, &errors);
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
        opt: c.opt && !c.fast,
        zero_burn: c.zero_burn,
    };
    let mut ran = Vec::new();
    for source in sources {
        if let Some(Err(err)) = &source.manifest {
            errors.push(format!("{}: {err}", source.label));
            if c.fail_fast {
                break;
            }
            continue;
        }
        let src = match input::load_source(source, cache)? {
            Ok(src) => src,
            Err(msg) => {
                errors.push(msg);
                if c.fail_fast {
                    break;
                }
                continue;
            }
        };
        let owners = owners(&src);
        let item = |l, i| item(owners.as_ref(), &src, l, i);
        let manifest = source
            .manifest
            .as_ref()
            .and_then(|r| r.as_ref().ok())
            .cloned();
        let mut stopped = false;
        for mut test in doc_test::discover(&source.label, &src, &item) {
            test.parse_path = source.parse_path.clone();
            test.manifest = manifest.clone();
            let outcome = doc_test::run_one(&test, o, Some(cache));
            let stop = c.fail_fast && matches!(outcome, Outcome::Failed(_));
            ran.push(Ran { test, outcome });
            if stop {
                stopped = true;
                break;
            }
        }
        if stopped {
            break;
        }
    }
    let passed = errors.is_empty() && !ran.iter().any(|r| matches!(r.outcome, Outcome::Failed(_)));
    stages::say(&doc_report::report(c, sources.len(), &ran, &errors, passed))?;
    Ok(if passed { Exit::Ok } else { Exit::Diagnostics })
}
