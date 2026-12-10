#![doc = "Call-site borrow-mode and `for` bound quick fixes: match an argument's `&`/`&mut` to its parameter, swap inverted loop bounds, and widen an empty `..` range to `..=`."]

use crate::analysis::{Analysis, Report};
use crate::imports::Source;
use crate::syntax_nodes;
use crate::syntax_ranges::node_span;
use recant_ast::diag::Code;
use recant_ast::span::Span;
use recant_syntax::grammar::Rule;

type Fix = (String, Span, String);

#[doc = "The fixes for a call-site borrow mismatch or a `for` bounds report, or none when `report` belongs to another quick fix."]
pub(crate) fn fix(doc: &Analysis, report: &Report, code: Code) -> Option<Vec<Fix>> {
    let source = &doc.graph.files[0];
    match code {
        Code::BorrowMutation => call_site(source, report),
        Code::ForBounds => Some(for_bounds(source, report).into_iter().collect()),
        _ => None,
    }
}

fn blank(text: &str) -> bool {
    text.chars().all(|c| matches!(c, ' ' | '\t'))
}

fn call_site(source: &Source, report: &Report) -> Option<Vec<Fix>> {
    let message = &report.message;
    let exclusive =
        message.contains("expects `&mut`, but argument `") && message.ends_with("uses `&`");
    let shared =
        message.contains("expects `&`, but argument `") && message.ends_with("uses `&mut`");
    if !exclusive && !shared {
        return None;
    }
    let at = report.span.start;
    let index = source.tokens.partition_point(|t| t.span.end <= at);
    let fix = if exclusive {
        to_exclusive(source, index, at)
    } else {
        to_shared(source, index, at)
    };
    Some(fix.into_iter().collect())
}

fn to_exclusive(source: &Source, index: usize, at: usize) -> Option<Fix> {
    let amp = source.tokens.get(index.checked_sub(1)?)?;
    if amp.text != "&" {
        return None;
    }
    let amp = amp.span;
    let title = "Change argument to &mut".to_owned();
    Some(if blank(source.text.get(amp.end..at)?) {
        (title, Span::new(amp.start, at), "&mut ".into())
    } else {
        (title, amp, "&mut".into())
    })
}

fn to_shared(source: &Source, index: usize, at: usize) -> Option<Fix> {
    let amp = source.tokens.get(index.checked_sub(2)?)?;
    let keyword = source.tokens.get(index - 1)?;
    if amp.text != "&" || keyword.text != "mut" {
        return None;
    }
    let (amp, keyword) = (amp.span, keyword.span);
    let tail = source.text.get(keyword.end..at)?;
    let title = "Change argument to &".to_owned();
    Some(
        if blank(source.text.get(amp.end..keyword.start)?) && blank(tail) {
            (title, Span::new(amp.start, at), "&".into())
        } else {
            let end = keyword.end + usize::from(tail.starts_with(' '));
            (title, Span::new(keyword.start, end), String::new())
        },
    )
}

#[doc = "The low bound, high bound, and exclusive range operator of the `for` whose bounds `report` covers, or none when a bound holds a minus sign: a negative bound wraps to a large word, so a swap would not mend it."]
fn bounds(source: &Source, report: &Report) -> Option<(Span, Span, Option<Span>)> {
    let tree = syntax_nodes::tree(source)?;
    let mut found = None;
    syntax_nodes::walk(&tree, &mut |node| {
        if node.rule != Rule::ForStatement || found.is_some() {
            return;
        }
        let kids = |rule: Rule| -> Vec<_> { node.kids.iter().filter(|k| k.rule == rule).collect() };
        let (low, high) = match (&kids(Rule::Expression)[..], &kids(Rule::ConstWord)[..]) {
            ([low, high], _) | ([], [low, high]) => (*low, *high),
            _ => return,
        };
        let wraps = (source.tokens.get(low.start..high.end))
            .is_none_or(|tokens| tokens.iter().any(|t| t.text.starts_with('-')));
        let (Some(low), Some(high)) = (
            node_span(&source.tokens, low),
            node_span(&source.tokens, high),
        ) else {
            return;
        };
        if low.end > high.start || Span::new(low.start, high.end) != report.span {
            return;
        }
        if wraps {
            return;
        }
        let range = kids(Rule::ExclusiveRange)
            .first()
            .and_then(|k| node_span(&source.tokens, k))
            .filter(|r| low.end <= r.start && r.end <= high.start);
        found = Some((low, high, range));
    });
    found
}

fn for_bounds(source: &Source, report: &Report) -> Option<Fix> {
    let rest = report.message.strip_prefix("the lower bound ")?;
    let (low, high, range) = bounds(source, report)?;
    let swap = || {
        let text = &source.text;
        (
            "Swap loop bounds".to_owned(),
            report.span,
            format!(
                "{}{}{}",
                &text[high.start..high.end],
                &text[low.end..high.start],
                &text[low.start..low.end]
            ),
        )
    };
    if rest.contains(" is above the upper bound ") {
        return Some(swap());
    }
    let (lo, hi) = rest.split_once(" must be below the exclusive upper bound ")?;
    let (lo, hi): (u32, u32) = (lo.parse().ok()?, hi.parse().ok()?);
    if lo > hi {
        Some(swap())
    } else if lo == hi {
        Some(("Change .. to ..=".to_owned(), range?, "..=".into()))
    } else {
        None
    }
}
