use crate::analysis::Analysis;
use crate::json::{Json, number, object, string};
use crate::{syntax_nodes, syntax_ranges};
use recant_syntax::grammar::Rule;
use std::collections::BTreeSet;

pub(crate) fn find(doc: &Analysis) -> Json {
    let source = &doc.graph.files[0];
    let lines = &doc.lines[0];
    let mut folds = BTreeSet::new();
    let mut push = |span: recant_ast::span::Span| {
        let start = lines.position(&source.text, span.start).line;
        let end = lines.position(&source.text, span.end).line;
        if start < end {
            folds.insert((start, end, None));
        }
    };
    if let Some(tree) = syntax_nodes::tree(source) {
        syntax_nodes::walk(tree, &mut |node| {
            use Rule::*;
            if matches!(
                node.rule,
                Procedure
                    | RegionDefinition
                    | LawDefinition
                    | ProofDefinition
                    | ConstMatch
                    | ConstMatchExpression
                    | ConstIfExpression
                    | ConstMatchExprArm
                    | ConstMatchArm
                    | ConstFunction
                    | StructDefinition
                    | EnumDefinition
                    | TraitDefinition
                    | TraitMethodItem
                    | TraitConstFnItem
                    | ImplBlock
                    | IfStatement
                    | ForStatement
                    | MatchStatement
                    | WithStatement
                    | LocalStatement
                    | LoopStatement
                    | ConstDeclaration
                    | ConstBlock
                    | ConstIf
                    | ConstFor
                    | ConstWhile
                    | ConstComprehension
                    | ConstLet
                    | ConstAssert
                    | ConstAssertStatement
                    | ModernProcedure
                    | ModernStructDefinition
                    | ModernEnumDefinition
                    | ModernConstDeclaration
                    | ModernIf
                    | ModernIfLet
                    | ModernConditional
                    | ModernFor
                    | ModernLoop
                    | ModernMatch
                    | ModernMatchArm
                    | ModernWith
                    | ModernBlock
            ) && let Some(span) = syntax_ranges::node_span(&source.tokens, node)
            {
                push(span);
            }
        });
    }
    for span in syntax_ranges::delimiters(source)
        .into_iter()
        .chain(syntax_ranges::legacy_blocks(source))
    {
        push(span);
    }
    let mut run = None;
    let mut previous = 0;
    for (line, span) in lines.spans().enumerate() {
        let text = source.text[span.start..span.end].trim_start();
        let kind = if text.starts_with("//") {
            Some("comment")
        } else if text
            .strip_prefix("import")
            .is_some_and(|tail| tail.starts_with(char::is_whitespace))
        {
            Some("imports")
        } else {
            None
        };
        if let Some((start, old)) = run
            && kind != Some(old)
        {
            if start < previous {
                folds.insert((start, previous, Some(old)));
            }
            run = None;
        }
        if let Some(kind) = kind
            && run.is_none()
        {
            run = Some((line, kind));
        }
        previous = line;
    }
    if let Some((start, kind)) = run
        && start < previous
    {
        folds.insert((start, previous, Some(kind)));
    }
    Json::Array(
        folds
            .into_iter()
            .map(|(start, end, kind)| {
                let mut value = object([("startLine", number(start)), ("endLine", number(end))]);
                if let Some(kind) = kind
                    && let Json::Object(fields) = &mut value
                {
                    fields.insert("kind".into(), string(kind));
                }
                value
            })
            .collect(),
    )
}
