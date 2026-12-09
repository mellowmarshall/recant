use crate::arrays::ArrayAccessKind;
use crate::borrow::Borrow;
use crate::engine::Cst;
use crate::grammar::Rule;
use crate::params::{Arg, RawStmt, VarKind};
use crate::read::{Reader, kids};
use recant_ast::ast::{Expr, MemOp, Name};
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;

#[derive(Clone, Debug)]
pub(crate) struct IndexedBorrow {
    pub(crate) array: Arg,
    pub(crate) index: Expr,
}

impl Reader<'_> {
    pub(crate) fn record_call(
        &self,
        s: &Cst,
        p: &Cst,
        span: Span,
    ) -> Result<Vec<RawStmt>, Diagnostic> {
        self.indexed_roots(s)?;
        let mut args = Vec::new();
        let mut swaps = Vec::new();
        let mut slots = Vec::new();
        for list in kids(s, Rule::ArgumentList) {
            for arg in kids(list, Rule::Argument) {
                if let Some(el) = kids(arg, Rule::ArrayElement).first() {
                    let (actual, exchange, allocated) = self.indexed_argument(arg, el, false)?;
                    args.push(actual);
                    swaps.extend(exchange);
                    slots.extend(allocated);
                } else {
                    args.extend(self.arg_place(arg)?);
                }
            }
        }
        let mut out: Vec<_> = slots.iter().map(|s| crate::scoped::zero(s, span)).collect();
        out.extend(swaps.iter().cloned());
        out.push(RawStmt::Call {
            uncall: s.rule == Rule::UncallStatement,
            proc: self.name(p)?,
            args,
            span,
        });
        out.extend(swaps.into_iter().rev());
        out.extend(slots.iter().map(|s| crate::scoped::zero(s, span)));
        Ok(out)
    }

    fn indexed_roots(&self, call: &Cst) -> Result<(), Diagnostic> {
        let mut seen = Vec::new();
        for arg in kids(call, Rule::ArgumentList)
            .into_iter()
            .flat_map(|list| kids(list, Rule::Argument))
        {
            let Some(el) = kids(arg, Rule::ArrayElement).first().copied() else {
                continue;
            };
            let path = self.place(kids(el, Rule::Place)[0])?;
            let mut locals = self.locals.borrow_mut();
            let source = locals.arg_place(path);
            let footprint = locals.structs.arg_footprint(&source);
            if footprint.iter().any(|key| seen.contains(key)) {
                return Err(Diagnostic::new(
                    Code::BorrowConflict,
                    self.span(arg),
                    "indexed arguments alias the same record array (L2)",
                ));
            }
            seen.extend(footprint);
        }
        Ok(())
    }

    pub(crate) fn indexed_argument(
        &self,
        arg: &Cst,
        el: &Cst,
        pattern: bool,
    ) -> Result<(Arg, Vec<RawStmt>, Vec<Name>), Diagnostic> {
        let span = self.span(el);
        let base = self
            .locals
            .borrow_mut()
            .arg_place(self.place(kids(el, Rule::Place)[0])?);
        let path = self.array_path(el)?;
        let array = self.locals.borrow_mut().arg_place(path);
        let (VarKind::GlobalStruct(ty) | VarKind::StructParam(ty)) = &array.kind else {
            return Err(Diagnostic::new(
                Code::ArrayKind,
                span,
                "indexed arguments require an array of records",
            ));
        };
        let Some((record, _)) = crate::record_arrays::parts(ty) else {
            return Err(Diagnostic::new(
                Code::ArrayKind,
                span,
                "indexed arguments require an array of records",
            ));
        };
        let record = record.to_owned();
        let index = if pattern {
            self.pattern_index(el)?
        } else {
            self.array_index(el)?
        };
        let mut locals = self.locals.borrow_mut();
        let (root, slots) = locals.allocate_record("$indexed_record", &record, span, false)?;
        let mut swaps = Vec::new();
        for (rel, slot) in locals.structs.leaf_scalars(&record).iter().zip(&slots) {
            let (rel, lane) = if let Some(rel) = rel.strip_suffix(".$lo") {
                (rel, 0)
            } else if let Some(rel) = rel.strip_suffix(".$hi") {
                (rel, 1)
            } else {
                (rel.as_str(), 0)
            };
            let key = match &array.kind {
                VarKind::GlobalStruct(_) => locals.structs.instances[&array.name.text].arrays[rel]
                    .0
                    .clone(),
                _ => format!("{}.{rel}", array.name.text),
            };
            locals
                .structs
                .slot_display
                .insert(slot.text.clone(), format!("{}.{rel}", array.source));
            if locals.is_secret(&key) {
                locals.secret.insert(slot.text.clone());
                locals.secret_params.insert(slot.text.clone());
            }
            swaps.push(RawStmt::ArrayAccess {
                kind: ArrayAccessKind::Mem {
                    op: MemOp::Exch,
                    x: slot.clone(),
                    lane,
                },
                array: Name { text: key, span },
                index: index.clone(),
                inverted: false,
                span,
            });
        }
        let mut actual = Arg {
            name: root,
            source: array.source.clone(),
            kind: VarKind::StructParam(record),
            borrow: Borrow::read(arg),
            secret: Vec::new(),
            indexed: None,
            dims: Vec::new(),
        };
        actual.secret = locals.arg_leaves(&actual);
        actual.indexed = Some(Box::new(IndexedBorrow { array: base, index }));
        Ok((actual, swaps, slots))
    }
}
