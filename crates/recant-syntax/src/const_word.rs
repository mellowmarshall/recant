use crate::const_expr::{ConstExpr, ConstValue};
use crate::engine::Cst;
use crate::lexer::Token;
use crate::read::Reader;
use crate::structs::StructLayout;
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;
use std::collections::{HashMap, HashSet};

pub(crate) fn evaluate(
    expr: &ConstExpr,
    span: Span,
    layout: &StructLayout,
    errors: &mut Vec<Diagnostic>,
) -> Option<u32> {
    if !word_operands(expr, &layout.consts, span, errors) {
        return None;
    }
    let value = expr.eval(layout, errors)?;
    value.word().or_else(|| {
        errors.push(Diagnostic::new(
            Code::InvalidConst,
            span,
            "expected a u32 const",
        ));
        None
    })
}

fn word_operands(
    expr: &ConstExpr,
    consts: &HashMap<String, ConstValue>,
    span: Span,
    errors: &mut Vec<Diagnostic>,
) -> bool {
    let invalid_span = match expr {
        ConstExpr::Lit(value) if value.word().is_none() => Some(span),
        ConstExpr::Name(name) if consts.get(&name.text).is_some_and(|v| v.word().is_none()) => {
            Some(name.span)
        }
        ConstExpr::Variant(ty, name)
            if consts
                .get(&format!("{}::{}", ty.text, name.text))
                .is_some_and(|v| v.word().is_none()) =>
        {
            Some(ty.span.to(name.span))
        }
        ConstExpr::Unary(_, at, value) => return word_operands(value, consts, *at, errors),
        ConstExpr::Bin(_, at, left, right) => {
            let a = word_operands(left, consts, *at, errors);
            let b = word_operands(right, consts, *at, errors);
            return a && b;
        }
        _ => None,
    };
    if let Some(span) = invalid_span {
        errors.push(Diagnostic::new(
            Code::InvalidConst,
            span,
            "expected a u32 const",
        ));
        false
    } else {
        true
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Syntax {
    tree: Cst,
    tokens: Vec<Token>,
    imported: bool,
}

impl Syntax {
    pub(crate) fn capture(node: &Cst, tokens: &[Token]) -> Self {
        let mut out = if crate::edition::is_modern(tokens) {
            tokens[..2].to_vec()
        } else {
            Vec::new()
        };
        let tree = copy(node, tokens, &mut out);
        Self {
            tree,
            tokens: out,
            imported: false,
        }
    }

    pub(crate) fn mark_imported(&mut self) {
        self.imported = true;
    }

    pub(crate) fn is_imported(&self) -> bool {
        self.imported
    }

    pub(crate) fn reanchor(&mut self, span: Span) {
        for token in &mut self.tokens {
            token.span = span;
        }
        self.imported = false;
    }

    pub(crate) fn validate(
        &self,
        layout: &StructLayout,
        errors: &mut Vec<Diagnostic>,
    ) -> Option<(u32, Span)> {
        if self.imported {
            return None;
        }
        let reader = Reader::new(&self.tokens);
        reader.locals.borrow_mut().structs = layout.clone();
        match reader.const_word(&self.tree) {
            Ok(word) => {
                let len = crate::structs::resolve_const(&word, layout, errors)?;
                if len == 0 {
                    errors.push(Diagnostic::new(
                        Code::ArraySize,
                        word.span(),
                        "array types must have length at least 1",
                    ));
                }
                Some((len, word.span()))
            }
            Err(error) => {
                errors.push(error);
                None
            }
        }
    }

    pub(crate) fn insert(&self, tokens: &mut Vec<Token>, span: Span) -> Cst {
        let start = tokens.len();
        let tree = copy(&self.tree, &self.tokens, tokens);
        if self.imported {
            for token in &mut tokens[start..] {
                token.span = span;
            }
        }
        tree
    }
}

fn copy(node: &Cst, tokens: &[Token], out: &mut Vec<Token>) -> Cst {
    let start = out.len();
    let kids = if node.kids.is_empty() {
        out.extend_from_slice(&tokens[node.start..node.end]);
        Vec::new()
    } else {
        let first = &node.kids[0];
        if node.start < first.start && first.start < node.end {
            out.extend_from_slice(&tokens[node.start..first.start]);
        }
        let kids = node.kids.iter().map(|n| copy(n, tokens, out)).collect();
        let last = node.kids.last().unwrap();
        if last.end > node.start && last.end < node.end {
            out.extend_from_slice(&tokens[last.end..node.end]);
        }
        kids
    };
    Cst {
        rule: node.rule,
        start,
        end: out.len(),
        kids,
    }
}

pub(crate) fn text(node: &Cst, tokens: &[Token]) -> String {
    let syntax = Syntax::capture(node, tokens);
    syntax.tokens[syntax.tree.start..syntax.tree.end]
        .iter()
        .map(|t| t.text.as_str())
        .collect::<Vec<_>>()
        .join(" ")
}

pub(crate) fn register_records(
    node: &mut Cst,
    tokens: &mut Vec<Token>,
    layout: &mut StructLayout,
) -> Result<(), Diagnostic> {
    let mut seen = HashSet::new();
    register_records_in(node, tokens, layout, &mut seen)
}

fn register_records_in(
    node: &mut Cst,
    tokens: &mut Vec<Token>,
    layout: &mut StructLayout,
    seen: &mut HashSet<String>,
) -> Result<(), Diagnostic> {
    use crate::grammar::Rule::{ConstWord, Identifier, StructDeclaration};
    if node.rule == StructDeclaration
        && let Some(size) = node.kids.iter().find(|n| n.rule == ConstWord)
    {
        let value = Reader::new(tokens).const_word(size)?;
        let spelling = text(size, tokens);
        let id = node.kids.iter_mut().find(|n| n.rule == Identifier).unwrap();
        let name = Reader::new(tokens).name(id)?;
        if let Some((record, _)) = crate::record_arrays::parts(&name.text) {
            let key = format!("[{record};{spelling}]");
            if seen.insert(key.clone()) {
                layout.record_lengths.insert(key.clone(), value);
            }
            crate::const_generics_check::replace(id, tokens, key, None);
        }
    }
    for child in &mut node.kids {
        register_records_in(child, tokens, layout, seen)?;
    }
    Ok(())
}

pub(crate) fn validate_aliases(layout: &StructLayout, errors: &mut Vec<Diagnostic>) {
    for alias in layout.aliases.values() {
        let mut kind = &alias.kind;
        let mut product = Some(1u32);
        while let crate::type_alias::AliasKind::Array(element, length) = kind {
            if length.is_imported() {
                break;
            }
            if let Some((len, span)) = length.validate(layout, errors)
                && let Some(previous) = product
            {
                product = previous.checked_mul(len);
                if product.is_none() {
                    errors.push(Diagnostic::new(
                        Code::ArraySize,
                        span,
                        "array type dimensions overflow 32 bits",
                    ));
                }
            }
            kind = element;
        }
    }
}
