use crate::analysis::Analysis;
use crate::cleanup_patterns;
use crate::imports::{Buffer, Buffers};
use crate::json::{Json, object, string};
use crate::utf16::Position;
use recant_ast::span::Span;
use recant_syntax::engine::Cst;
use recant_syntax::grammar::Rule;
use recant_syntax::lexer::Token;

pub(crate) fn actions(doc: &Analysis, params: &Json, range: (Position, Position)) -> Json {
    let Json::Array(mut actions) = crate::quickfix::actions(doc, params, range) else {
        unreachable!()
    };
    if let Some(action) = crate::organize_imports::action(doc, params) {
        actions.push(action);
    }
    if let Some(action) = crate::extract_proc::action(doc, params, range) {
        actions.push(action);
    }
    let allowed = params
        .get("context")
        .and_then(|c| c.get("only"))
        .and_then(Json::array)
        .is_none_or(|only| {
            only.is_empty()
                || only
                    .iter()
                    .any(|k| matches!(k.str(), Some("" | "refactor" | "refactor.rewrite")))
        });
    if !allowed || !doc.diagnostics.is_empty() {
        return Json::Array(actions);
    }
    let source = &doc.graph.files[0];
    let (Some(start), Some(end)) = (
        doc.lines[0].offset(&source.text, range.0),
        doc.lines[0].offset(&source.text, range.1),
    ) else {
        return Json::Array(actions);
    };
    let Some(tree) = crate::syntax_nodes::tree(source) else {
        return Json::Array(actions);
    };
    let surface = Surface {
        text: &source.text,
        tokens: &source.tokens,
        modern: recant_syntax::edition::is_modern(&source.tokens),
    };
    let mut edits = Vec::new();
    crate::syntax_nodes::walk(&tree, &mut |node| {
        if surface.modern && node.rule == Rule::ConstRecordField {
            let words = &surface.tokens[node.start..node.end];
            if let [name, colon, value] = words
                && colon.text == ":"
                && name.text == value.text
                && name.kind == recant_syntax::lexer::Kind::Identifier
                && surface.comments(surface.span(node)).is_empty()
            {
                edits.push(Edit {
                    span: surface.span(node),
                    replacement: name.text.clone(),
                    title: "Use field shorthand",
                });
            }
        }
        if node.rule == Rule::Statements {
            statements(&surface, node, &mut edits);
        }
        if node.rule == Rule::Cast {
            casts(doc, &surface, node, &mut edits);
        }
    });
    crate::cleanup_v2::edits(&source.text, &source.tokens, &tree, &mut edits);
    crate::invert_refactor::edits(
        &crate::statement_selection::Surface {
            text: &source.text,
            tokens: &source.tokens,
        },
        &tree,
        start,
        end,
        &mut edits,
    );
    let selection = crate::statement_selection::Surface {
        text: &source.text,
        tokens: &source.tokens,
    };
    crate::if_let_refactor::edits(&selection, &tree, start, end, &mut edits);
    crate::let_annotation::edits(doc, &selection, &tree, start, end, &mut edits);
    edits.sort_by_key(|e| (e.span, e.title));
    edits.dedup_by(|a, b| a.span == b.span && a.title == b.title);
    for edit in edits {
        let overlaps = if start == end {
            edit.span.start <= start && start <= edit.span.end
        } else {
            edit.span.start < end && start < edit.span.end
        };
        if !overlaps || !valid(doc, &edit) {
            continue;
        }
        actions.push(object([
            ("title", string(edit.title)),
            ("kind", string("refactor.rewrite")),
            (
                "edit",
                object([(
                    "changes",
                    object([(
                        &source.uri,
                        Json::Array(vec![object([
                            ("range", doc.lines[0].range(&source.text, edit.span)),
                            ("newText", string(edit.replacement)),
                        ])]),
                    )]),
                )]),
            ),
        ]));
    }
    Json::Array(actions)
}

pub(crate) struct Edit {
    pub(crate) span: Span,
    pub(crate) replacement: String,
    pub(crate) title: &'static str,
}
struct Surface<'a> {
    text: &'a str,
    tokens: &'a [Token],
    modern: bool,
}

impl Surface<'_> {
    fn span(&self, node: &Cst) -> Span {
        Span::new(
            self.tokens[node.start].span.start,
            self.tokens[node.end - 1].span.end,
        )
    }

    fn comments(&self, span: Span) -> String {
        let mut start = span.start;
        let mut output = String::new();
        for token in self
            .tokens
            .iter()
            .filter(|t| span.start <= t.span.start && t.span.end <= span.end)
        {
            let gap = &self.text[start..token.span.start];
            if let Some(i) = gap.find("//") {
                output.push(' ');
                output.push_str(&gap[i..]);
            }
            start = token.span.end;
        }
        let gap = &self.text[start..span.end];
        if let Some(i) = gap.find("//") {
            output.push(' ');
            output.push_str(&gap[i..]);
        }
        output
    }

    fn remove(&self, statements: &[&Cst], first: usize, last: usize, title: &'static str) -> Edit {
        let mut span = Span::new(
            self.span(statements[first]).start,
            self.span(statements[last]).end,
        );
        if let Some(next) = self
            .tokens
            .get(statements[last].end)
            .filter(|t| t.text == ";")
        {
            span.end = next.span.end;
        } else if first > 0
            && let Some(previous) = self
                .tokens
                .get(statements[first].start - 1)
                .filter(|t| t.text == ";")
        {
            span.start = previous.span.start;
        }
        let mut replacement = if first == 0 && last + 1 == statements.len() && !self.modern {
            "skip".into()
        } else {
            String::new()
        };
        replacement.push_str(&self.comments(span));
        Edit {
            span,
            replacement,
            title,
        }
    }
}

fn statements(source: &Surface<'_>, node: &Cst, edits: &mut Vec<Edit>) {
    let statements: Vec<_> = node
        .kids
        .iter()
        .filter(|n| n.rule == Rule::Statement)
        .collect();
    for (i, statement) in statements.iter().enumerate() {
        let Some(node) = statement.kids.first() else {
            continue;
        };
        if cleanup_patterns::zero(source.tokens, node) {
            edits.push(source.remove(&statements, i, i, "Remove zero update (zero-update)"));
        }
        if source.modern && node.rule == Rule::SkipStatement {
            edits.push(source.remove(&statements, i, i, "Remove redundant skip (redundant-skip)"));
        }
        if let Some(next) = statements.get(i + 1).and_then(|s| s.kids.first())
            && cleanup_patterns::inverse(source.tokens, node, next)
        {
            edits.push(source.remove(
                &statements,
                i,
                i + 1,
                "Remove canceling statements (inverse-pair)",
            ));
        }
    }
}

fn casts(doc: &Analysis, source: &Surface<'_>, node: &Cst, edits: &mut Vec<Edit>) {
    let Some(first) = node.kids.first() else {
        return;
    };
    let mut previous = crate::cleanup_casts::expression_type(doc, first, 64).flatten();
    for target in node.kids.iter().filter(|n| n.rule == Rule::CastType) {
        let token = &source.tokens[target.start];
        let ty = token.text.as_str();
        if matches!(ty, "u32" | "i32" | "u64" | "i64") && previous == Some(ty) {
            let start = source.text[..source.tokens[target.start - 1].span.start]
                .trim_end_matches([' ', '\t'])
                .len();
            let span = Span::new(start, source.span(target).end);
            edits.push(Edit {
                span,
                replacement: source.comments(span),
                title: "Remove identity cast (identity-cast)",
            });
        }
        previous = crate::symbols::scalar(ty).then_some(ty);
    }
}

pub(crate) fn valid(doc: &Analysis, edit: &Edit) -> bool {
    let mut text = doc.graph.files[0].text.clone();
    text.replace_range(edit.span.start..edit.span.end, &edit.replacement);
    valid_text(doc, text)
}

pub(crate) fn valid_text(doc: &Analysis, text: String) -> bool {
    let source = &doc.graph.files[0];
    let mut buffers: Buffers = doc
        .graph
        .files
        .iter()
        .map(|file| {
            (
                file.uri.clone(),
                Buffer {
                    text: file.text.clone(),
                    version: 0,
                },
            )
        })
        .collect();
    buffers.insert(source.uri.clone(), Buffer { text, version: 0 });
    Analysis::new(&source.uri, &buffers).diagnostics.is_empty()
}
