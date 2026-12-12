use super::{Checked, Edit, Finding, Rule, fix};
use recant_syntax::cleanup::{Cleanup, scan as rewrites};
use recant_syntax::engine::Cst;
use recant_syntax::lexer::Token;
use std::path::Path;

pub(super) fn scan(
    path: &Path,
    src: &str,
    tokens: &[Token],
    tree: &Cst,
    checked: &Checked,
    findings: &mut Vec<Finding>,
) {
    for rewrite in rewrites(src, tokens, tree) {
        let text = &src[rewrite.span.start..rewrite.span.end];
        let name = tokens
            .iter()
            .rev()
            .find(|token| token.span.end <= rewrite.span.end)
            .map_or(text, |token| token.text.as_str());
        let (rule, message, suggestion) = match rewrite.cleanup {
            Cleanup::UnusedConstMut => (
                Rule::UnusedConstMut,
                format!("No assignment in scope changes {name}"),
                "Remove the unused mut",
            ),
            Cleanup::RedundantRotate => (
                Rule::RedundantRotate,
                "Rotating by a whole multiple of the word width preserves the value".into(),
                "Remove the redundant rotation",
            ),
            Cleanup::UnusedLocal => (
                Rule::UnusedLocal,
                "The body never names this local and its delocal value equals its initial value"
                    .into(),
                "Replace the local block with its body",
            ),
            Cleanup::SelfSwap => (
                Rule::SelfSwap,
                "Swapping a place with itself preserves its value".into(),
                "Remove the no-op self-swap",
            ),
            Cleanup::DoubleSwap => (
                Rule::DoubleSwap,
                "The second swap exchanges the same two places back".into(),
                "Remove the cancelling swap pair",
            ),
            Cleanup::UnusedConstLet => (
                Rule::UnusedConstLet,
                format!("Nothing in scope reads or assigns {name}"),
                "Remove the binding or prefix its name with _",
            ),
            Cleanup::EmptyElse => (
                Rule::EmptyElse,
                "The else block is empty".into(),
                "Remove the empty else block",
            ),
            Cleanup::RedundantMatchGuard(true) => (
                Rule::RedundantMatchGuard,
                "Match guard is always true".into(),
                "Remove the redundant guard",
            ),
            Cleanup::RedundantMatchGuard(false) => (
                Rule::RedundantMatchGuard,
                "Match guard is always false and the arm can never run".into(),
                "Remove the arm or change its guard",
            ),
            Cleanup::RedundantAssert => (
                Rule::RedundantAssert,
                "The assertion is always true".into(),
                "Remove the redundant assert",
            ),
            Cleanup::DoubleNegation => (
                Rule::DoubleNegation,
                "Applying the same negation twice preserves the value".into(),
                "Remove the double negation",
            ),
            Cleanup::ZeroShift => (
                Rule::ZeroShift,
                "Shifting by zero preserves the value".into(),
                "Remove the shift by zero",
            ),
            Cleanup::EmptyWith => (
                Rule::EmptyWith,
                "The with block has an empty setup".into(),
                "Replace the with block with its body",
            ),
            Cleanup::IdentityOp => (
                Rule::IdentityOp,
                "The identity operand preserves the value".into(),
                "Remove the identity operation",
            ),
            Cleanup::RedundantBoolCmp => (
                Rule::RedundantBoolCmp,
                "Comparing with a boolean literal is redundant".into(),
                "Use the boolean value or its negation",
            ),
            Cleanup::SelfComparison(true) => (
                Rule::SelfComparison,
                "Comparing a value with itself is always true".into(),
                "Compare two different values or remove the comparison",
            ),
            Cleanup::SelfComparison(false) => (
                Rule::SelfComparison,
                "Comparing a value with itself is always false".into(),
                "Compare two different values or remove the comparison",
            ),
            Cleanup::IdempotentOp => (
                Rule::IdempotentOp,
                "Combining a value with itself preserves the value".into(),
                "Remove the idempotent operation",
            ),
            Cleanup::SelfCancel(xor) => (
                Rule::SelfCancel,
                if xor {
                    "XORing a value with itself is always zero"
                } else {
                    "Subtracting a value from itself is always zero"
                }
                .into(),
                "Use two different values or replace with zero",
            ),
            Cleanup::RedundantBoolLogic => (
                Rule::RedundantBoolLogic,
                "The boolean identity operand preserves the value".into(),
                "Remove the redundant boolean operand",
            ),
            Cleanup::NoopConstAssign => (
                Rule::NoopConstAssign,
                "This assignment preserves the target value".into(),
                "Remove the no-op assignment",
            ),
        };
        let edit = rewrite
            .edit
            .map(|(span, replacement)| Edit { span, replacement });
        if rule == Rule::UnusedConstMut
            && !edit.as_ref().is_some_and(|edit| {
                checked
                    .recheck(path, &edit.apply(src), false)
                    .is_ok_and(|next| fix::same_control_and_data(checked, &next))
            })
        {
            continue;
        }
        let edit = edit.filter(|edit| {
            rule != Rule::UnusedLocal
                || !src.lines().any(|line| line.starts_with("// run:"))
                || checked
                    .recheck(path, &edit.apply(src), false)
                    .is_ok_and(|next| next.mir.vars == checked.mir.vars)
        });
        findings.push(Finding {
            rule,
            span: rewrite.span,
            message,
            suggestion: suggestion.into(),
            edit,
        });
    }
}
