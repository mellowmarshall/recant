use crate::cleanup_actions::Edit;
use crate::statement_selection::Surface;
use recant_syntax::engine::Cst;
use recant_syntax::grammar::Rule;
use recant_syntax::lexer::{Kind, Token};

const USE: &str = "Use struct field shorthand";
const EXPAND: &str = "Expand struct field shorthand";

fn name(token: &Token) -> bool {
    token.kind == Kind::Identifier && token.text != "_"
}

fn rewrite(words: &[Token]) -> Option<(String, &'static str)> {
    match words {
        [field, colon, value] if colon.text == ":" && name(field) && value.text == field.text => {
            Some((field.text.clone(), USE))
        }
        [field, colon, qualifier, value]
            if colon.text == ":"
                && qualifier.text == "mut"
                && name(field)
                && value.text == field.text =>
        {
            Some((format!("mut {}", field.text), USE))
        }
        [field] if name(field) => Some((format!("{0}: {0}", field.text), EXPAND)),
        [qualifier, field] if qualifier.text == "mut" && name(field) => {
            Some((format!("{0}: mut {0}", field.text), EXPAND))
        }
        _ => None,
    }
}

pub(crate) fn edits(surface: &Surface<'_>, tree: &Cst, out: &mut Vec<Edit>) {
    if !recant_syntax::edition::is_modern(surface.tokens) {
        return;
    }
    crate::syntax_nodes::walk(tree, &mut |node| {
        if !matches!(node.rule, Rule::ConstRecordField | Rule::ConstFieldPattern) {
            return;
        }
        let span = surface.span(node);
        if surface.slice(node).contains("//") {
            return;
        }
        if let Some((replacement, title)) = rewrite(&surface.tokens[node.start..node.end]) {
            out.push(Edit {
                span,
                replacement,
                title,
            });
        }
    });
}
