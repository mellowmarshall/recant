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
        let (rule, message, suggestion) = match rewrite.cleanup {
            Cleanup::UnusedConstMut => (
                Rule::UnusedConstMut,
                format!(
                    "No assignment in scope changes {}",
                    text.trim_start_matches("mut").trim_start()
                ),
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
        };
        let edit = Edit {
            span: rewrite.edit,
            replacement: rewrite.replacement,
        };
        if rule == Rule::UnusedConstMut
            && !Checked::read(path, &edit.apply(src))
                .is_ok_and(|next| fix::same_control_and_data(checked, &next))
        {
            continue;
        }
        findings.push(Finding {
            rule,
            span: rewrite.span,
            message,
            suggestion: suggestion.into(),
            edit: Some(edit),
        });
    }
}
