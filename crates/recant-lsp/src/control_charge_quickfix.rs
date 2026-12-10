#![doc = "Control-flow charge quick fixes: make the two arms of an `if` leave the same park flags, make a loop's top see the same park flags on return as on entry, and give a call the park flags its callee needs."]

use crate::analysis::Report;
use crate::charge_quickfix::{close_block, indent, legacy_lines, line_start, place, statement_at};
use crate::imports::Source;
use crate::syntax_nodes;
use recant_ast::span::Span;
use recant_syntax::engine::Cst;
use recant_syntax::grammar::Rule;

type Fix = (String, Span, String);

const JOIN: &str = "the two arms of this `if` leave different park flags: ";
const LOOP: &str = "this loop's top has other park flags on a return than on entry: ";

#[doc = "A charge state a quick fix can move between."]
#[derive(Clone, Copy, PartialEq)]
enum Flag {
    Live,
    Parked(bool),
}

#[doc = "The charge state named by `state`, or none when no statement can reach it."]
fn flag(state: &str) -> Option<Flag> {
    match state {
        "live" => Some(Flag::Live),
        "parked" => Some(Flag::Parked(false)),
        "parked NullZero" => Some(Flag::Parked(true)),
        _ => None,
    }
}

#[doc = "Each place and its two charge states in a report, or none when any entry is not a live state paired with a parked state."]
fn entries(message: &str, prefix: &str) -> Option<Vec<(String, Flag, Flag)>> {
    let list = message.strip_prefix(prefix)?;
    let mut out = Vec::new();
    for entry in list.split(", ") {
        let (name, states) = entry.strip_prefix('`')?.split_once("` (")?;
        let (a, b) = states.strip_suffix(')')?.split_once(" and ")?;
        let (a, b) = (flag(a)?, flag(b)?);
        if (a == Flag::Live) == (b == Flag::Live) {
            return None;
        }
        out.push((place(name)?, a, b));
    }
    (!out.is_empty()).then_some(out)
}

#[doc = "The statements that move every place from its first state to its second, without repeats."]
fn steps(entries: &[(String, Flag, Flag)], forward: bool) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for (var, a, b) in entries {
        let (from, to) = if forward { (*a, *b) } else { (*b, *a) };
        let op = match (from, to) {
            (Flag::Live, Flag::Parked(false)) => "park",
            (Flag::Live, Flag::Parked(true)) => "parkz",
            (Flag::Parked(false), Flag::Live) => "wake",
            _ => "wakez",
        };
        let statement = format!("{op} {var}");
        if !out.contains(&statement) {
            out.push(statement);
        }
    }
    out
}

fn wakes_only(statements: &[String]) -> bool {
    statements
        .iter()
        .all(|s| s.starts_with("wake ") || s.starts_with("wakez "))
}

#[doc = "The smallest node of one of `rules` whose source span holds the report."]
fn innermost(tree: &Cst, source: &Source, report: &Report, rules: &[Rule]) -> Option<Cst> {
    let mut best: Option<(usize, Cst)> = None;
    syntax_nodes::walk(tree, &mut |node| {
        if !rules.contains(&node.rule) || node.end <= node.start {
            return;
        }
        let start = source.tokens[node.start].span.start;
        let end = source.tokens[node.end - 1].span.end;
        let holds = start <= report.span.start && report.span.end <= end;
        if holds && best.as_ref().is_none_or(|(size, _)| end - start < *size) {
            best = Some((end - start, node.clone()));
        }
    });
    best.map(|(_, node)| node)
}

fn arms(node: &Cst) -> Vec<&Cst> {
    node.kids
        .iter()
        .filter(|k| k.rule == Rule::Statements)
        .collect()
}

fn modern(source: &Source) -> bool {
    recant_syntax::edition::is_modern(&source.tokens)
}

#[doc = "The edit that puts `statements` at the end of the statement block `arm`."]
fn append(source: &Source, arm: &Cst, statements: &[String]) -> Option<(Span, String)> {
    if arm.end <= arm.start {
        return None;
    }
    if modern(source) {
        if source.tokens[arm.start].text != "{" {
            return None;
        }
        return close_block(source, arm.start, arm.end, statements);
    }
    let text = &source.text;
    let tokens = &source.tokens;
    let last = &tokens[arm.end - 1];
    let next = tokens.get(arm.end)?;
    if !text[last.span.end..next.span.start].contains('\n') {
        return Some((
            Span::point(last.span.end),
            format!("; {}", statements.join("; ")),
        ));
    }
    let pad = legacy_pad(source, arm, next.span.start);
    Some(legacy_lines(source, arm.end - 1, &pad, statements))
}

#[doc = "The indent of the first statement of legacy block `arm`, or two spaces past the line of `outer`."]
fn legacy_pad(source: &Source, arm: &Cst, outer: usize) -> String {
    let text = &source.text;
    let first = source.tokens[arm.start].span.start;
    if text[line_start(text, first)..first].trim().is_empty() {
        indent(text, first).to_owned()
    } else {
        format!("{}  ", indent(text, outer))
    }
}

#[doc = "The edit that adds an `else` arm holding `statements` after the `then` arm."]
fn add_else(source: &Source, then: &Cst, statements: &[String]) -> Option<(Span, String)> {
    let text = &source.text;
    let tokens = &source.tokens;
    let close = tokens.get(then.end.checked_sub(1)?)?;
    if modern(source) {
        if close.text != "}" || tokens[then.start].text != "{" {
            return None;
        }
        let close_pad = indent(text, close.span.start);
        if !text[line_start(text, close.span.start)..close.span.start]
            .trim()
            .is_empty()
        {
            return Some((
                Span::point(close.span.end),
                format!(" else {{ {} }}", statements.join("; ")),
            ));
        }
        let prev = &tokens[then.end - 2];
        let pad = if prev.text == "{" {
            format!("{close_pad}  ")
        } else {
            indent(text, prev.span.start).to_owned()
        };
        let body: String = statements.iter().map(|s| format!("{pad}{s}\n")).collect();
        return Some((
            Span::point(close.span.end),
            format!(" else {{\n{body}{close_pad}}}"),
        ));
    }
    let fi = tokens.get(then.end)?;
    if fi.text != "fi" {
        return None;
    }
    if !text[close.span.end..fi.span.start].contains('\n') {
        return Some((
            Span::point(fi.span.start),
            format!("else {} ", statements.join("; ")),
        ));
    }
    let fi_pad = indent(text, fi.span.start);
    let pad = legacy_pad(source, then, fi.span.start);
    let body: Vec<String> = statements.iter().map(|s| format!("{pad}{s}")).collect();
    Some((
        Span::point(line_start(text, fi.span.start)),
        format!("{fi_pad}else\n{}\n", body.join(";\n")),
    ))
}

#[doc = "Candidate edits that make both arms of the `if` at the report leave the same park flags, waking first."]
pub(crate) fn joins(source: &Source, report: &Report) -> Vec<Fix> {
    let Some(entries) = entries(&report.message, JOIN) else {
        return Vec::new();
    };
    let Some(tree) = syntax_nodes::tree(source) else {
        return Vec::new();
    };
    let Some(node) = innermost(
        &tree,
        source,
        report,
        &[Rule::IfStatement, Rule::ModernIfLet],
    ) else {
        return Vec::new();
    };
    let arms = arms(&node);
    let Some(then) = arms.first() else {
        return Vec::new();
    };
    let mut out: Vec<(bool, Fix)> = Vec::new();
    for forward in [true, false] {
        let statements = steps(&entries, forward);
        let joined = statements.join("; ");
        let wake = wakes_only(&statements);
        if let Some((span, text)) = append(source, then, &statements) {
            let title = format!("Insert `{joined}` at end of `if` branch");
            out.push((wake, (title, span, text)));
        }
        let other = match arms.get(1) {
            Some(arm) => append(source, arm, &statements)
                .map(|edit| (format!("Insert `{joined}` at end of `else` branch"), edit)),
            None => add_else(source, then, &statements)
                .map(|edit| (format!("Add `else` branch with `{joined}`"), edit)),
        };
        if let Some((title, (span, text))) = other {
            out.push((wake, (title, span, text)));
        }
    }
    out.sort_by_key(|(wake, _)| !wake);
    out.into_iter().map(|(_, fix)| fix).collect()
}

#[doc = "Candidate edits that give the loop at the report the same park flags on return as on entry."]
pub(crate) fn loops(source: &Source, report: &Report) -> Vec<Fix> {
    let Some(entries) = entries(&report.message, LOOP) else {
        return Vec::new();
    };
    let Some(tree) = syntax_nodes::tree(source) else {
        return Vec::new();
    };
    let Some(node) = innermost(
        &tree,
        source,
        report,
        &[Rule::LoopStatement, Rule::ForStatement],
    ) else {
        return Vec::new();
    };
    let statements = steps(&entries, false);
    let joined = statements.join("; ");
    let blocks: Vec<(&Cst, String)> = match arms(&node).as_slice() {
        [body] => vec![(*body, "loop".to_owned())],
        [first, second] => vec![
            (*first, "`do` block".to_owned()),
            (*second, "`loop` block".to_owned()),
        ],
        _ => Vec::new(),
    };
    blocks
        .into_iter()
        .filter_map(|(arm, name)| {
            let (span, text) = append(source, arm, &statements)?;
            Some((format!("Insert `{joined}` at end of {name}"), span, text))
        })
        .collect()
}

#[doc = "The statements that give every variable of a call-flags report the charge state its callee needs, without repeats, or none when any entry cannot be moved."]
fn call_steps(message: &str) -> Option<Vec<String>> {
    if !message.starts_with("call ") && !message.starts_with("uncall ") {
        return None;
    }
    let (_, list) = message.split_once(": ")?;
    let mut statements: Vec<String> = Vec::new();
    for entry in list.split("; ") {
        let (name, rest) = entry.split_once(" is ")?;
        let (have, want) = rest.split_once(", it needs ")?;
        let var = place(name)?;
        let ops: &[&str] = match (flag(have)?, flag(want)?) {
            (Flag::Parked(false), Flag::Live) => &["wake"],
            (Flag::Parked(true), Flag::Live) => &["wakez"],
            (Flag::Live, Flag::Parked(false)) => &["park"],
            (Flag::Live, Flag::Parked(true)) => &["parkz"],
            (Flag::Parked(false), Flag::Parked(true)) => &["wake", "parkz"],
            (Flag::Parked(true), Flag::Parked(false)) => &["wakez", "park"],
            _ => return None,
        };
        for op in ops {
            let statement = format!("{op} {var}");
            if !statements.contains(&statement) {
                statements.push(statement);
            }
        }
    }
    (!statements.is_empty()).then_some(statements)
}

#[doc = "The edit that puts the wakes and parks a call needs just before the call statement at the report."]
pub(crate) fn call_flags(source: &Source, report: &Report) -> Vec<Fix> {
    let Some(statements) = call_steps(&report.message) else {
        return Vec::new();
    };
    let Some((first, _)) =
        syntax_nodes::tree(source).and_then(|tree| statement_at(&tree, source, report.span))
    else {
        return Vec::new();
    };
    let how = source.tokens[first].text.as_str();
    if !matches!(how, "call" | "uncall" | "cant" | "recant") {
        return Vec::new();
    }
    let joined = statements.join("; ");
    let title = format!("Insert `{joined}` before `{how}`");
    let text = &source.text;
    let start = source.tokens[first].span.start;
    let head = line_start(text, start);
    if !text[head..start].trim().is_empty() {
        return vec![(title, Span::point(start), format!("{joined}; "))];
    }
    let pad = &text[head..start];
    let end = if modern(source) { "" } else { ";" };
    let lines: String = statements
        .iter()
        .map(|s| format!("{pad}{s}{end}\n"))
        .collect();
    vec![(title, Span::point(head), lines)]
}
