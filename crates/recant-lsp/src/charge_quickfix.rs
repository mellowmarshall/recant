#![doc = "Charge and entry-point quick fixes: wake a parked variable before a statement uses it, wake what `main` leaves parked, remove a redundant `wake` or `park`, and add a missing `main`."]

use crate::analysis::{Analysis, Report};
use crate::imports::Source;
use crate::syntax_nodes;
use recant_ast::diag::Code;
use recant_ast::span::Span;
use recant_syntax::engine::Cst;
use recant_syntax::grammar::Rule;

type Fix = (String, Span, String);

pub(crate) fn fix(doc: &Analysis, report: &Report, code: Code) -> Option<Vec<Fix>> {
    let source = &doc.graph.files[0];
    match code {
        Code::ParkedAccess => Some(parked_access(source, report).into_iter().collect()),
        Code::EndParked => Some(end_parked(source, report).into_iter().collect()),
        Code::WakeLive => Some(redundant(source, report, &["wake", "wakez"])),
        Code::ParkParked => Some(redundant(source, report, &["park", "parkz"])),
        Code::NoMain => Some(vec![no_main(source)]),
        Code::SelfSwap => Some(self_swap(source, report)),
        Code::ContractEffect => Some(contract_eq(source, report).into_iter().collect()),
        Code::MisplacedOld => Some(unwrap_old(source, report).into_iter().collect()),
        Code::JoinFlags => Some(crate::control_charge_quickfix::joins(source, report)),
        Code::LoopFlags => Some(crate::control_charge_quickfix::loops(source, report)),
        Code::CallFlags => Some(crate::control_charge_quickfix::call_flags(source, report)),
        _ => None,
    }
}

#[doc = "The `wake`/`wakez` statement for each variable the report names, or none when any entry is not a plain parked variable."]
fn wakes(message: &str) -> Option<Vec<(&'static str, String)>> {
    let list = message
        .split_once("`main` ends with ")?
        .1
        .split_once(" parked;")?
        .0;
    let mut out: Vec<(&'static str, String)> = Vec::new();
    for entry in list.split(", ") {
        let (name, state) = entry.strip_prefix('`')?.split_once("` (")?;
        let op = wake_op(state.strip_suffix(')')?)?;
        let var = place(name)?;
        if !out.iter().any(|(o, v)| *o == op && *v == var) {
            out.push((op, var));
        }
    }
    (!out.is_empty()).then_some(out)
}

#[doc = "The statement that wakes a variable in charge state `state`, or none when `state` is not a parked state."]
fn wake_op(state: &str) -> Option<&'static str> {
    match state {
        "parked" => Some("wake"),
        "parked NullZero" => Some("wakez"),
        _ => None,
    }
}

#[doc = "The source place of the lowered variable `name`, without a lane suffix, or none for an empty or compiler-made name."]
pub(crate) fn place(name: &str) -> Option<String> {
    if name.is_empty() || name.starts_with('$') {
        return None;
    }
    let base = name
        .strip_suffix("__lo")
        .or_else(|| name.strip_suffix("__hi"))
        .unwrap_or(name);
    Some(base.replace("__", "."))
}

#[doc = "The variable and its charge state named by a parked-access report."]
fn parked_name(message: &str) -> Option<(&str, &str)> {
    if let Some(rest) = message.strip_prefix("cannot borrow ") {
        let (name, rest) = rest.split_once(" in ")?;
        return Some((name, rest.rsplit_once(": it is ")?.1));
    }
    let (name, rest) = message.split_once(" is ")?;
    Some((name, rest.split_once(" here, and ")?.0))
}

#[doc = "The innermost statement of a statement block that holds `at`, as a token range."]
pub(crate) fn statement_at(node: &Cst, source: &Source, at: Span) -> Option<(usize, usize)> {
    let holds = |n: &Cst| {
        n.start < n.end
            && source.tokens[n.start].span.start <= at.start
            && at.end <= source.tokens[n.end - 1].span.end
    };
    node.kids.iter().filter(|n| holds(n)).find_map(|kid| {
        statement_at(kid, source, at).or_else(|| {
            (node.rule == Rule::Statements && kid.rule == Rule::Statement)
                .then_some((kid.start, kid.end))
        })
    })
}

fn parked_access(source: &Source, report: &Report) -> Option<Fix> {
    let (name, state) = parked_name(&report.message)?;
    let op = wake_op(state)?;
    let var = place(name)?;
    let tree = syntax_nodes::tree(source)?;
    let (first, _) = statement_at(&tree, source, report.span)?;
    let text = &source.text;
    let start = source.tokens[first].span.start;
    let title = format!("Wake `{var}` before statement");
    let head = line_start(text, start);
    if !text[head..start].trim().is_empty() {
        return Some((title, Span::point(start), format!("{op} {var}; ")));
    }
    let pad = &text[head..start];
    let end = if recant_syntax::edition::is_modern(&source.tokens) {
        ""
    } else {
        ";"
    };
    Some((title, Span::point(head), format!("{pad}{op} {var}{end}\n")))
}

#[doc = "The token range `[start, end)` of the top-level procedure named `main`."]
fn main_range(source: &Source) -> Option<(usize, usize)> {
    let tree = syntax_nodes::tree(source)?;
    tree.kids.iter().find_map(|node| {
        if node.rule != Rule::Procedure {
            return None;
        }
        let tokens = &source.tokens[node.start..node.end];
        let named = tokens
            .iter()
            .position(|t| matches!(t.text.as_str(), "fn" | "procedure"))
            .and_then(|at| tokens.get(at + 1))
            .is_some_and(|t| t.text == "main");
        named.then_some((node.start, node.end))
    })
}

pub(crate) fn line_start(text: &str, offset: usize) -> usize {
    text[..offset].rfind('\n').map_or(0, |at| at + 1)
}

fn line_end(text: &str, offset: usize) -> usize {
    text[offset..]
        .find('\n')
        .map_or(text.len(), |at| offset + at)
}

pub(crate) fn indent(text: &str, offset: usize) -> &str {
    let rest = &text[line_start(text, offset)..];
    &rest[..rest.len() - rest.trim_start_matches([' ', '\t']).len()]
}

fn end_parked(source: &Source, report: &Report) -> Option<Fix> {
    let wakes = wakes(&report.message)?;
    let title = match wakes.as_slice() {
        [(_, var)] => format!("Wake `{var}` at end of `main`"),
        _ => "Wake parked variables at end of `main`".into(),
    };
    let statements: Vec<String> = wakes
        .iter()
        .map(|(op, var)| format!("{op} {var}"))
        .collect();
    let (start, end) = main_range(source)?;
    let (span, text) = if recant_syntax::edition::is_modern(&source.tokens) {
        close_block(source, start, end, &statements)?
    } else {
        let last = source.tokens.get(end.checked_sub(1)?)?;
        let pad = indent(&source.text, last.span.start);
        let pad = if pad.is_empty() { "  " } else { pad };
        legacy_lines(source, end - 1, pad, &statements)
    };
    Some((title, span, text))
}

#[doc = "The edit that puts `statements` on new lines at `pad` after legacy token `last`, keeping any comment on its line."]
pub(crate) fn legacy_lines(
    source: &Source,
    last: usize,
    pad: &str,
    statements: &[String],
) -> (Span, String) {
    let text = &source.text;
    let last = &source.tokens[last];
    let body: Vec<String> = statements.iter().map(|s| format!("{pad}{s}")).collect();
    let eol = line_end(text, last.span.end);
    let tail = &text[last.span.end..eol];
    (
        Span::new(last.span.end, eol),
        format!(";{tail}\n{}", body.join(";\n")),
    )
}

#[doc = "The edit that puts `statements` at the end of the modern block whose tokens are `[start, end)`."]
pub(crate) fn close_block(
    source: &Source,
    start: usize,
    end: usize,
    statements: &[String],
) -> Option<(Span, String)> {
    let text = &source.text;
    let tokens = &source.tokens;
    let last = tokens.get(end.checked_sub(1)?)?;
    if last.text != "}" || end < start + 2 {
        return None;
    }
    let prev = &tokens[end - 2];
    let close = last.span.start;
    if text[line_start(text, close)..close].trim().is_empty() {
        let pad = if prev.text == "{" {
            format!("{}  ", indent(text, close))
        } else {
            indent(text, prev.span.start).to_owned()
        };
        let body: String = statements.iter().map(|s| format!("{pad}{s}\n")).collect();
        return Some((Span::point(line_start(text, close)), body));
    }
    let joined = statements.join("; ");
    match prev.text.as_str() {
        "{" => Some((Span::new(prev.span.end, close), format!(" {joined} "))),
        ";" => Some((Span::point(prev.span.end), format!(" {joined}"))),
        _ => Some((Span::point(prev.span.end), format!("; {joined}"))),
    }
}

#[doc = "Removal candidates for the redundant `wake` or `park` at the report, cleanest first."]
fn redundant(source: &Source, report: &Report, keywords: &[&str]) -> Vec<Fix> {
    let tokens = &source.tokens;
    let text = &source.text;
    let Some(at) = tokens.iter().position(|t| {
        keywords.contains(&t.text.as_str())
            && t.span.start <= report.span.start
            && report.span.start < t.span.end
    }) else {
        return Vec::new();
    };
    let keyword = &tokens[at];
    let mut stop = at + 1;
    while let Some(t) = tokens.get(stop)
        && !matches!(t.text.as_str(), ";" | "}")
        && !text[keyword.span.start..t.span.start].contains('\n')
    {
        stop += 1;
    }
    if stop == at + 1 {
        return Vec::new();
    }
    let statement = Span::new(keyword.span.start, tokens[stop - 1].span.end);
    remove_statement(
        source,
        statement,
        &format!("Remove redundant `{}`", keyword.text),
    )
}

#[doc = "Removal candidates for the statement at `statement`, cleanest first, none of which deletes a comment."]
fn remove_statement(source: &Source, statement: Span, title: &str) -> Vec<Fix> {
    let text = &source.text;
    let tokens = &source.tokens;
    let first = line_start(text, statement.start);
    let last = line_end(text, statement.end);
    let before = &text[first..statement.start];
    let after = &text[statement.end..last];
    let own_line = before.trim().is_empty() && matches!(after.trim(), "" | ";");
    let mut spans = Vec::new();
    if own_line {
        spans.push((Span::new(first, (last + 1).min(text.len())), String::new()));
    }
    let tail = after.trim_start();
    if let Some(rest) = tail.strip_prefix(';') {
        let gap = rest.len() - rest.trim_start_matches([' ', '\t']).len();
        let end = statement.end + (after.len() - rest.len()) + gap;
        spans.push((Span::new(statement.start, end), String::new()));
    }
    let head = text[..statement.start].trim_end();
    if head.ends_with(';') && !after.contains("//") {
        spans.push((Span::new(head.len() - 1, statement.end), String::new()));
    }
    if before.trim_end().ends_with('{') && tail.starts_with('}') {
        let lead = before.len() - before.trim_end().len();
        spans.push((
            Span::new(statement.start - lead, statement.end),
            String::new(),
        ));
    }
    if own_line && !recant_syntax::edition::is_modern(tokens) {
        spans.push((statement, "skip".into()));
    }
    spans
        .into_iter()
        .filter(|(span, _)| !text[span.start..span.end].contains("//"))
        .map(|(span, replacement)| (title.to_owned(), span, replacement))
        .collect()
}

#[doc = "The source span of the first node of rule `rule` whose span satisfies `fits`."]
fn node_span(
    source: &Source,
    rule: Rule,
    fits: impl Fn(Span) -> bool,
) -> Option<(Span, usize, usize)> {
    let tree = syntax_nodes::tree(source)?;
    let mut found = None;
    syntax_nodes::walk(&tree, &mut |node| {
        if found.is_some() || node.rule != rule || node.end <= node.start {
            return;
        }
        let span = Span::new(
            source.tokens[node.start].span.start,
            source.tokens[node.end - 1].span.end,
        );
        if fits(span) {
            found = Some((span, node.start, node.end));
        }
    });
    found
}

fn self_swap(source: &Source, report: &Report) -> Vec<Fix> {
    let at = report.span;
    node_span(source, Rule::Swap, |s| {
        s.start <= at.start && at.end <= s.end
    })
    .map(|(swap, _, _)| remove_statement(source, swap, "Remove self-swap"))
    .unwrap_or_default()
}

fn contract_eq(source: &Source, report: &Report) -> Option<Fix> {
    let (_, start, end) = node_span(source, Rule::ContractAssignment, |s| s == report.span)?;
    let assign = source.tokens[start..end].iter().find(|t| t.text == "=")?;
    Some(("Replace `=` with `==`".into(), assign.span, "==".into()))
}

fn unwrap_old(source: &Source, report: &Report) -> Option<Fix> {
    let (_, start, end) = node_span(source, Rule::OldValue, |s| s == report.span)?;
    let tokens = &source.tokens[start..end];
    let n = tokens.len();
    if n < 4 || tokens[0].text != "old" || tokens[1].text != "(" || tokens[n - 1].text != ")" {
        return None;
    }
    let inner = &source.text[tokens[2].span.start..tokens[n - 2].span.end];
    Some((
        "Remove `old(...)` wrapper".into(),
        report.span,
        inner.into(),
    ))
}

fn no_main(source: &Source) -> Fix {
    let text = &source.text;
    let sep = if text.is_empty() {
        ""
    } else if text.ends_with('\n') {
        "\n"
    } else {
        "\n\n"
    };
    let (title, body) = if recant_syntax::edition::is_modern(&source.tokens) {
        ("Add empty `fn main()`", "fn main() {}\n")
    } else {
        ("Add empty `procedure main`", "procedure main\n  skip\n")
    };
    (
        title.into(),
        Span::point(text.len()),
        format!("{sep}{body}"),
    )
}
