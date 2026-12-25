use crate::composite_init::Shape;
use crate::engine::Cst;
use crate::grammar::Rule;
use crate::params::RawStmt;
use crate::read::{Reader, kids};
use crate::read_expr::Value;
use crate::scoped::desugar;
use recant_ast::ast::{MemOp, Name, UpdateOp};
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;

pub(crate) fn composite(node: &Cst) -> bool {
    node.kids
        .iter()
        .any(|k| matches!(k.rule, Rule::ModernNamedType | Rule::ModernArrayType))
}

pub(crate) fn initializers(node: &Cst) -> Vec<&Cst> {
    node.kids
        .iter()
        .filter(|k| matches!(k.rule, Rule::Expression | Rule::ConstArrayValue))
        .collect()
}

impl Reader<'_> {
    fn composite_initializer(&self, binding: &Cst, init: &Cst) -> Result<Vec<RawStmt>, Diagnostic> {
        let id = kids(binding, Rule::Identifier)[0];
        let name = self.name(id)?;
        self.init_no_self(init, &name)?;
        let place = Cst {
            rule: Rule::Place,
            start: id.start,
            end: id.end,
            kids: vec![id.clone()],
        };
        let shape = self.init_shape(&place)?;
        let first = self.locals.borrow().slot_count();
        let (values, reads) = self.capture_reads(|| self.init_values(&shape, init))?;
        let mut values = values.into_iter();
        let mut out = Vec::new();
        self.init_updates(&shape, &mut values, self.span(init), &mut out)?;
        self.wrap_reads(reads, out, first, self.span(init))
    }

    fn init_no_self(&self, node: &Cst, name: &Name) -> Result<(), Diagnostic> {
        if node.rule == Rule::Place
            && self
                .place(node)?
                .first()
                .is_some_and(|n| n.text == name.text)
        {
            return Err(Diagnostic::new(
                Code::SelfUpdate,
                self.span(node),
                "composite initializer reads its own local (L2)",
            ));
        }
        for child in &node.kids {
            self.init_no_self(child, name)?;
        }
        Ok(())
    }

    fn init_updates(
        &self,
        shape: &Shape,
        values: &mut impl Iterator<Item = Value>,
        span: Span,
        out: &mut Vec<RawStmt>,
    ) -> Result<(), Diagnostic> {
        match shape {
            Shape::Scalar(leaf, index) => {
                let value = values.next().expect("one initializer per leaf");
                self.locals.borrow_mut().secret_init(
                    &leaf.words[0],
                    "this composite local",
                    [&value.taint, &None],
                );
                let words = if leaf.ty.is_wide() {
                    crate::wide_expr::assign(value, leaf.ty, span)?.to_vec()
                } else {
                    if value.hi.is_some() {
                        return Err(crate::composite_init::mismatch(span));
                    }
                    crate::typecheck_stmt::check_assign(
                        leaf.ty,
                        value.ty,
                        span,
                        &mut self.locals.borrow_mut().errors,
                    );
                    vec![value.lo]
                };
                let target = if index.is_some() {
                    self.bulk_scratch(leaf, span)
                } else {
                    leaf.words.clone()
                };
                let exchange = if let Some(index) = index {
                    out.extend(target.iter().map(|n| desugar::zero(n, span)));
                    crate::bulk_ops::access(MemOp::Exch, &target, leaf, index.clone(), span)?
                } else {
                    Vec::new()
                };
                out.extend(exchange.clone());
                out.extend(
                    target
                        .iter()
                        .zip(words)
                        .map(|(n, v)| desugar::update(UpdateOp::Xor, n, v, span)),
                );
                out.extend(exchange);
                if index.is_some() {
                    out.extend(target.iter().map(|n| desugar::zero(n, span)));
                }
            }
            Shape::Record(_, fields) => {
                for (_, child) in fields {
                    self.init_updates(child, values, span, out)?;
                }
            }
            Shape::Array(elements) => {
                for child in elements {
                    self.init_updates(child, values, span, out)?;
                }
            }
        }
        Ok(())
    }

    pub(crate) fn composite_let(
        &self,
        node: &Cst,
    ) -> Result<(Vec<Name>, Vec<RawStmt>), Diagnostic> {
        let slots = self.record_binding(node)?;
        let (arrays, scalars): (Vec<_>, Vec<_>) = slots
            .into_iter()
            .partition(|s| self.locals.borrow().arrays.contains_key(&s.text));
        let mut out = self.local_zeroes(&arrays, self.span(node));
        if let Some(init) = initializers(node).first() {
            out.extend(self.composite_initializer(node, init)?);
        }
        Ok((scalars, out))
    }

    pub(crate) fn initialized_local_record(&self, node: &Cst) -> Result<Vec<RawStmt>, Diagnostic> {
        let span = self.span(node);
        let slots = self.record_binding(node)?;
        let checks = self.local_zeroes(&slots, span);
        let body = kids(node, Rule::Statements)[0];
        let init = initializers(node);
        let mut out = checks.clone();
        for value in &init {
            if value.start < body.start {
                out.extend(self.composite_initializer(node, value)?);
            }
        }
        out.extend(self.stmts(body)?);
        let names = kids(node, Rule::Identifier);
        self.locals
            .borrow_mut()
            .delocal(&self.name(names[0])?, &self.name(names[1])?);
        for value in &init {
            if value.start > body.end {
                out.extend(self.composite_initializer(node, value)?);
            }
        }
        self.locals.borrow_mut().close();
        out.extend(checks);
        Ok(out)
    }
}
