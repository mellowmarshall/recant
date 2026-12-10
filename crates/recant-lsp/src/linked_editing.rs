use crate::analysis::Analysis;
use crate::json::{Json, object, string};
use crate::symbols::{self, Class};
use crate::syntax_nodes;
use recant_ast::span::Span;
use recant_syntax::grammar::Rule;
use recant_syntax::lexer::{Kind, Token};
use std::collections::BTreeSet;
use std::ops::Range;

#[doc = "The identifier shape a client may type while the linked ranges stay in sync."]
const WORD_PATTERN: &str = "[A-Za-z_][A-Za-z0-9_]*";

#[doc = "Links the `local` name, its uses in the block, and the matching `delocal` name of the block variable at the offset."]
pub(crate) fn find(doc: &Analysis, offset: usize) -> Json {
    linked(doc, offset).map_or(Json::Null, |spans| {
        let source = &doc.graph.files[0];
        let ranges = spans
            .into_iter()
            .map(|span| doc.lines[0].range(&source.text, span))
            .collect();
        object([
            ("ranges", Json::Array(ranges)),
            ("wordPattern", string(WORD_PATTERN)),
        ])
    })
}

#[doc = "The identifier token covering `offset`, including a cursor immediately at its end before punctuation or whitespace."]
fn identifier_at(tokens: &[Token], offset: usize) -> Option<usize> {
    let index = symbols::token_at(tokens, offset)?;
    if tokens[index].kind == Kind::Identifier {
        Some(index)
    } else {
        index.checked_sub(1).filter(|&prev| {
            tokens[prev].span.end == offset && tokens[prev].kind == Kind::Identifier
        })
    }
}

fn linked(doc: &Analysis, offset: usize) -> Option<Vec<Span>> {
    let source = &doc.graph.files[0];
    let tokens = &source.tokens;
    let index = identifier_at(tokens, offset)?;
    let cursor = &tokens[index];
    let hit = doc.resolve(0, index)?;
    if hit.file != 0 || hit.symbol.class != Class::Variable {
        return None;
    }
    let declaration = hit.symbol.selection;
    let block = block(doc, declaration)?;
    let spans: BTreeSet<(usize, usize)> = block
        .filter(|&i| {
            let token = &tokens[i];
            token.kind == Kind::Identifier
                && token.text == hit.symbol.name
                && doc
                    .resolve(0, i)
                    .is_some_and(|use_| use_.file == 0 && use_.symbol.selection == declaration)
        })
        .map(|i| (tokens[i].span.start, tokens[i].span.end))
        .collect();
    (spans.len() >= 2 && spans.contains(&(cursor.span.start, cursor.span.end))).then(|| {
        spans
            .into_iter()
            .map(|(start, end)| Span::new(start, end))
            .collect()
    })
}

#[doc = "The token range of the `local` statement that declares the name and closes it with a `delocal` of the same spelling."]
fn block(doc: &Analysis, declaration: Span) -> Option<Range<usize>> {
    let source = &doc.graph.files[0];
    let tokens = &source.tokens;
    let tree = syntax_nodes::tree(source)?;
    let mut found = None;
    syntax_nodes::walk(&tree, &mut |node| {
        if node.rule != Rule::LocalStatement {
            return;
        }
        let names: Vec<_> = node
            .kids
            .iter()
            .filter(|kid| kid.rule == Rule::Identifier)
            .collect();
        if let [local, delocal] = names.as_slice()
            && tokens[local.start].span == declaration
            && tokens[local.start].text == tokens[delocal.start].text
        {
            found = Some(node.start..node.end);
        }
    });
    found
}
