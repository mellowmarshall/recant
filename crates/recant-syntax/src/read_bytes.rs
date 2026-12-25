use crate::arrays::ArrayAccessKind;
use crate::const_expr::{ConstExpr, ConstValue};
use crate::engine::Cst;
use crate::grammar::Rule;
use crate::params::{RawStmt, VarKind};
use crate::read::{Reader, kids};
use crate::scoped::desugar;
use crate::types::{ExprType, ScalarType};
use recant_ast::ast::{Expr, ExprKind, Stmt, StmtKind, UpdateOp};
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;
use std::sync::Arc;

impl Reader<'_> {
    pub(crate) fn byte_string(&self, n: &Cst) -> Result<Vec<u8>, Diagnostic> {
        self.toks
            .get(n.start)
            .and_then(|token| crate::literals::decode(&token.text, true))
            .ok_or_else(|| self.odd(n))
    }

    pub(crate) fn byte_expr(&self, n: &Cst) -> Result<ConstExpr, Diagnostic> {
        let span = self.span(n);
        if n.rule == Rule::ByteLength
            && let Some(call) = kids(n, Rule::ConstCall).first()
        {
            return Ok(ConstExpr::ByteLength(
                Box::new(self.const_call(call)?),
                span,
            ));
        }
        if n.rule == Rule::ByteLength
            && let Some(value) = self.array_length(n)?
        {
            return Ok(value);
        }
        let bytes = if let [literal] = kids(n, Rule::ByteStringLiteral)[..] {
            ConstExpr::Lit(ConstValue::Bytes(self.byte_string(literal)?.into()))
        } else if let [name] = kids(n, Rule::Identifier)[..] {
            ConstExpr::Name(self.name(name)?)
        } else {
            return Err(self.odd(n));
        };
        if n.rule == Rule::ByteLength {
            return Ok(ConstExpr::ByteLength(Box::new(bytes), span));
        }
        let [index] = kids(n, Rule::Expression)[..] else {
            return Err(self.odd(n));
        };
        Ok(ConstExpr::ByteIndex(
            Box::new(bytes),
            Box::new(self.const_expr(index)?),
            span,
        ))
    }

    pub(crate) fn is_byte_index(&self, el: &Cst) -> bool {
        if !kids(el, Rule::Identifier).is_empty() {
            return false;
        }
        kids(el, Rule::Place)
            .first()
            .and_then(|place| self.place(place).ok())
            .is_some_and(
                |path| matches!(path.as_slice(), [name] if self.byte_const(&name.text).is_some()),
            )
    }

    pub(crate) fn named_byte_index(
        &self,
        el: &Cst,
        require_byte_const: bool,
    ) -> Result<Option<ConstExpr>, Diagnostic> {
        if !kids(el, Rule::Identifier).is_empty() {
            return Ok(None);
        }
        let [place] = &kids(el, Rule::Place)[..] else {
            return Err(self.odd(el));
        };
        let path = self.place(place)?;
        let [name] = path.as_slice() else {
            return Ok(None);
        };
        if require_byte_const && self.byte_const(&name.text).is_none() {
            return Ok(None);
        }
        let mut value = ConstExpr::Name(name.clone());
        for index in kids(el, Rule::Expression) {
            value = ConstExpr::ByteIndex(
                Box::new(value),
                Box::new(self.const_expr(index)?),
                self.span(el),
            );
        }
        Ok(Some(value))
    }

    pub(crate) fn fold_word(
        &self,
        n: &Cst,
        parsed: ConstExpr,
    ) -> Result<(Expr, ExprType), Diagnostic> {
        let (value, errors) = {
            let locals = self.locals.borrow();
            let mut errors = Vec::new();
            let value = parsed.eval(&locals.structs, &mut errors);
            (value, errors)
        };
        let span = self.span(n);
        if let Some(ConstValue::Word(value)) = value {
            return Ok((literal(value, span), ExprType::Literal(value)));
        }
        if !errors.is_empty() {
            self.locals.borrow_mut().errors.extend(errors);
            return Ok((literal(0, span), ExprType::Error));
        }
        Err(self.byte_operand_error(span))
    }

    pub(crate) fn byte_operand_error(&self, span: Span) -> Diagnostic {
        Diagnostic::new(
            Code::TypeMismatch,
            span,
            "a byte string requires indexing, len, or a fixed byte array destination",
        )
    }

    fn byte_const(&self, name: &str) -> Option<Arc<[u8]>> {
        let locals = self.locals.borrow();
        match locals.structs.consts.get(name)? {
            ConstValue::Bytes(bytes) => Some(Arc::clone(bytes)),
            _ => None,
        }
    }

    fn byte_rhs(&self, rhs: &Cst) -> Result<Option<Arc<[u8]>>, Diagnostic> {
        let rhs = if rhs.rule == Rule::Primary
            && let [inner] = kids(rhs, Rule::Expression)[..]
        {
            return self.byte_rhs(inner);
        } else {
            rhs
        };
        match rhs.rule {
            Rule::ByteStringLiteral => Ok(Some(self.byte_string(rhs)?.into())),
            Rule::Place => {
                let path = self.place(rhs)?;
                Ok(match path.as_slice() {
                    [name] => self.byte_const(&name.text),
                    _ => None,
                })
            }
            _ => match rhs.kids.as_slice() {
                [child] => self.byte_rhs(child),
                _ => Ok(None),
            },
        }
    }

    pub(crate) fn byte_array_update(
        &self,
        place: &Cst,
        rhs: &Cst,
        op: UpdateOp,
        span: Span,
    ) -> Result<Option<Vec<RawStmt>>, Diagnostic> {
        let Some(bytes) = self.byte_rhs(rhs)? else {
            return Ok(None);
        };
        let path = self.place(place)?;
        let mut locals = self.locals.borrow_mut();
        let array = locals.arg_place(path);
        let (len, elem_ty) = match array.kind {
            VarKind::GlobalArray(len, elem_ty) | VarKind::ArrayParam(len, elem_ty) => {
                (len, elem_ty)
            }
            _ => return Err(self.byte_operand_error(span)),
        };
        if !matches!(elem_ty, ScalarType::Word | ScalarType::U8)
            || !matches!(op, UpdateOp::Add | UpdateOp::Sub | UpdateOp::Xor)
        {
            return Err(self.byte_operand_error(span));
        }
        if usize::try_from(len).ok() != Some(bytes.len()) {
            return Err(Diagnostic::new(
                Code::ArraySize,
                self.span(rhs),
                format!(
                    "byte string has length {} but array {} has length {len}",
                    bytes.len(),
                    array.source
                ),
            ));
        }
        let slot = locals.fresh_temp("$arr", span);
        Ok(Some(
            bytes
                .iter()
                .enumerate()
                .map(|(index, &byte)| RawStmt::ArrayAccess {
                    kind: ArrayAccessKind::Update {
                        op,
                        slot: slot.clone(),
                        rhs: literal(u32::from(byte), self.span(rhs)),
                    },
                    array: array.name.clone(),
                    index: literal(index as u32, span),
                    inverted: false,
                    span,
                })
                .collect(),
        ))
    }

    pub(crate) fn byte_index_xor(
        &self,
        dest: &Cst,
        element: &Cst,
        span: Span,
    ) -> Result<Option<Vec<RawStmt>>, Diagnostic> {
        let Some(expr) = self.named_byte_index(element, true)? else {
            return Ok(None);
        };
        let (value, value_ty) = self.fold_word(element, expr)?;
        let (x, target_ty) = self.write_place(dest)?;
        if target_ty.is_some_and(ScalarType::is_wide) {
            let pair = self.locals.borrow().wide_words(&x);
            return Ok(Some(
                pair.into_iter()
                    .zip([value, literal(0, span)])
                    .map(|(x, value)| desugar::update(UpdateOp::Xor, &x, value, span))
                    .collect(),
            ));
        }
        if let Some(target_ty) = target_ty {
            crate::typecheck_stmt::check_update(
                UpdateOp::Xor,
                target_ty,
                value_ty,
                span,
                &mut self.locals.borrow_mut().errors,
            );
        }
        Ok(Some(vec![RawStmt::Core(Stmt {
            kind: StmtKind::Update {
                op: UpdateOp::Xor,
                x,
                e: value,
            },
            span,
        })]))
    }
}

fn literal(value: u32, span: Span) -> Expr {
    Expr {
        kind: ExprKind::Lit(value),
        span,
    }
}
