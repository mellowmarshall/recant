use crate::cleanup_actions::Edit;
use recant_syntax::cleanup::{Cleanup, scan};
use recant_syntax::engine::Cst;
use recant_syntax::lexer::Token;

pub(crate) fn edits(text: &str, tokens: &[Token], tree: &Cst, edits: &mut Vec<Edit>) {
    let has_runs = text.lines().any(|line| line.starts_with("// run:"));
    for rewrite in scan(text, tokens, tree) {
        if rewrite.cleanup == Cleanup::UnusedLocal && has_runs {
            continue;
        }
        let Some((span, replacement)) = rewrite.edit else {
            continue;
        };
        edits.push(Edit {
            span,
            replacement,
            title: match rewrite.cleanup {
                Cleanup::UnusedConstMut => "Remove unused mut (unused-const-mut)",
                Cleanup::RedundantRotate => "Remove redundant rotate (redundant-rotate)",
                Cleanup::UnusedLocal => "Remove unused local (unused-local)",
                Cleanup::SelfSwap => "Remove no-op self-swap (self-swap)",
                Cleanup::DoubleSwap => "Remove cancelling swap pair (double-swap)",
                Cleanup::EmptyElse => "Remove empty else block (empty-else)",
                Cleanup::RedundantMatchGuard(_) => {
                    "Remove always-true guard (redundant-match-guard)"
                }
                Cleanup::RedundantAssert => "Remove always-true assert (redundant-assert)",
                Cleanup::DoubleNegation => "Remove double negation (double-negation)",
                Cleanup::ZeroShift => "Remove shift by zero (zero-shift)",
                Cleanup::EmptyWith => "Remove empty with setup (empty-with)",
                Cleanup::IdentityOp => "Remove identity operation (identity-op)",
                Cleanup::RedundantBoolCmp => {
                    "Remove boolean literal comparison (redundant-bool-cmp)"
                }
                Cleanup::IdempotentOp => "Remove idempotent operation (idempotent-op)",
                Cleanup::RedundantBoolLogic => "Simplify boolean logic (redundant-bool-logic)",
                Cleanup::NoopConstAssign => "Remove no-op const assignment (noop-const-assign)",
                Cleanup::UnusedConstLet | Cleanup::SelfComparison(_) | Cleanup::SelfCancel(_) => {
                    continue;
                }
            },
        });
    }
}
