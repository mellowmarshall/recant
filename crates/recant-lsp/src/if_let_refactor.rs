use crate::cleanup_actions::Edit;
use crate::statement_selection::Surface;
use recant_syntax::engine::Cst;
use recant_syntax::grammar::Rule;

const TO_MATCH: &str = "Convert if let to match";
const TO_IF_LET: &str = "Convert match to if let";

pub(crate) fn edits(
    surface: &Surface<'_>,
    tree: &Cst,
    start: usize,
    end: usize,
    out: &mut Vec<Edit>,
) {
    if !recant_syntax::edition::is_modern(surface.tokens) {
        return;
    }
    crate::syntax_nodes::walk(tree, &mut |node| {
        let (title, rewrite) = match node.rule {
            Rule::ConstIf | Rule::ConstIfExpression | Rule::ModernIfLet => {
                (TO_MATCH, to_match(surface, node))
            }
            Rule::ConstMatch | Rule::ConstMatchExpression | Rule::MatchStatement => {
                (TO_IF_LET, to_if_let(surface, node))
            }
            _ => return,
        };
        let Some((head, replacement)) = rewrite else {
            return;
        };
        let span = surface.span(node);
        let head = surface.tokens[head].span.end;
        if (span.start <= start && start <= head) || (start <= span.start && span.end <= end) {
            out.push(Edit {
                span,
                replacement,
                title,
            });
        }
    });
}

fn block(node: &Cst) -> bool {
    matches!(node.rule, Rule::ConstBlock | Rule::Statements)
}

fn lossy(surface: &Surface<'_>, node: &Cst, kept: &[&Cst]) -> bool {
    let whole = surface.span(node);
    let mut at = whole.start;
    for part in kept {
        let span = surface.span(part);
        if surface.text[at..span.start].contains("//") {
            return true;
        }
        at = span.end;
    }
    surface.text[at..whole.end].contains("//")
}

fn body(surface: &Surface<'_>, node: &Cst, indent: &str) -> String {
    if block(node) {
        surface
            .shifted(surface.span(node), indent)
            .trim_start()
            .to_owned()
    } else {
        format!("{{ {} }}", surface.slice(node))
    }
}

fn to_match(surface: &Surface<'_>, node: &Cst) -> Option<(usize, String)> {
    if surface.tokens.get(node.start + 1)?.text != "let" {
        return None;
    }
    let [pattern, _, subject, yes, rest @ ..] = node.kids.as_slice() else {
        return None;
    };
    if pattern.rule != Rule::MatchPattern || !block(yes) {
        return None;
    }
    let no = match rest {
        [] => None,
        [no] if block(no) && surface.tokens[no.start].text == "{" => Some(no),
        _ => return None,
    };
    let mut kept = vec![pattern, subject, yes];
    kept.extend(no);
    if lossy(surface, node, &kept) {
        return None;
    }
    let indent = surface.indent(surface.span(node).start);
    let inner = format!("{indent}  ");
    let first = body(surface, yes, &inner);
    let second = no.map_or_else(|| "{}".to_owned(), |no| body(surface, no, &inner));
    let (pattern, subject) = (surface.slice(pattern), surface.slice(subject));
    let text = if surface.slice(node).contains('\n') {
        format!(
            "match {subject} {{\n{inner}{pattern} => {first},\n{inner}_ => {second},\n{indent}}}"
        )
    } else {
        format!("match {subject} {{ {pattern} => {first}, _ => {second} }}")
    };
    Some((yes.start, text))
}

fn to_if_let(surface: &Surface<'_>, node: &Cst) -> Option<(usize, String)> {
    let arms: Vec<_> = node
        .kids
        .iter()
        .filter(|n| {
            matches!(
                n.rule,
                Rule::ConstMatchArm | Rule::ConstMatchExprArm | Rule::MatchArm
            )
        })
        .collect();
    let [first, second] = arms[..] else {
        return None;
    };
    if arms
        .iter()
        .any(|arm| arm.kids.iter().any(|n| n.rule == Rule::ConstMatchGuard))
    {
        return None;
    }
    let subject = node.kids.first()?;
    let open = node.kids.iter().find(|n| n.rule == Rule::LeftBrace)?;
    let pattern = first
        .kids
        .first()
        .filter(|n| n.rule == Rule::MatchPattern)?;
    let wildcard = second
        .kids
        .first()
        .filter(|n| n.rule == Rule::MatchPattern)?;
    if surface.slice(pattern) == "_" || surface.slice(wildcard) != "_" {
        return None;
    }
    let (yes, no) = (first.kids.last()?, second.kids.last()?);
    let no =
        Some(no).filter(|no| node.rule == Rule::ConstMatchExpression || no.end - no.start != 2);
    let mut kept = vec![subject, pattern, yes];
    kept.extend(no);
    if lossy(surface, node, &kept) {
        return None;
    }
    let indent = surface.indent(surface.span(node).start);
    let mut text = format!(
        "if let {} = {} {}",
        surface.slice(pattern),
        surface.slice(subject),
        body(surface, yes, indent)
    );
    if let Some(no) = no {
        text.push_str(" else ");
        text.push_str(&body(surface, no, indent));
    }
    Some((open.start, text))
}
