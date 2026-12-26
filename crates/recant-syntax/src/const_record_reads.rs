use crate::const_expr::ConstValue;
use crate::const_fn::invalid;
use crate::engine::Cst;
use crate::grammar::Rule;
use crate::read::{Reader, kids};
use crate::read_expr::Value;
use crate::scoped::desugar;
use crate::types::ExprType;
use crate::wide64::{bin, lit};
use recant_ast::ast::{BinOp, Expr, Name};
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;

pub(crate) struct Selection {
    pub(crate) values: Vec<ConstValue>,
    pub(crate) index: Expr,
}

impl Reader<'_> {
    pub(crate) fn const_record_selection(
        &self,
        node: &Cst,
    ) -> Result<Option<Selection>, Diagnostic> {
        self.composite_selection(node, false)
    }

    pub(crate) fn composite_selection(
        &self,
        node: &Cst,
        arrays: bool,
    ) -> Result<Option<Selection>, Diagnostic> {
        let mut node = node;
        while !matches!(
            node.rule,
            Rule::Place | Rule::ArrayElement | Rule::VariantTag
        ) {
            let [child] = node.kids.as_slice() else {
                return Ok(None);
            };
            node = child;
        }
        let span = self.span(node);
        if node.rule == Rule::VariantTag {
            let (owner, member) = self.variant_tag(node)?;
            let key = format!(
                "{}::{}",
                owner.text.trim_start_matches("enum "),
                member.text
            );
            return Ok(self
                .locals
                .borrow()
                .structs
                .consts
                .get(&key)
                .filter(|v| {
                    matches!(v, ConstValue::Record(..) | ConstValue::RecordArray(..))
                        || arrays && matches!(v, ConstValue::Array(..))
                })
                .map(|v| Selection {
                    values: vec![v.clone()],
                    index: lit(0, span),
                }));
        }
        let place = if node.rule == Rule::ArrayElement {
            kids(node, Rule::Place)[0]
        } else {
            node
        };
        let path = self.place(place)?;
        let value = self
            .locals
            .borrow()
            .structs
            .consts
            .get(&path[0].text)
            .cloned();
        let Some(value) = value.filter(|v| {
            matches!(v, ConstValue::Record(..) | ConstValue::RecordArray(..))
                || arrays && matches!(v, ConstValue::Array(..))
        }) else {
            return Ok(None);
        };
        let mut selection = Selection {
            values: vec![value],
            index: lit(0, span),
        };
        for field in &path[1..] {
            selection.field(field)?;
        }
        if node.rule == Rule::ArrayElement {
            for index in kids(node, Rule::Expression) {
                self.const_record_index(&mut selection, index)?;
            }
            for field in kids(node, Rule::Identifier) {
                selection.field(&self.name(field)?)?;
            }
        }
        Ok(Some(selection))
    }

    fn const_record_index(&self, selection: &mut Selection, index: &Cst) -> Result<(), Diagnostic> {
        let span = self.span(index);
        let values = selection
            .values
            .iter()
            .map(|v| elements(v, span))
            .collect::<Result<Vec<_>, _>>()?;
        let len = values[0].len();
        let constant = self
            .const_expr(index)
            .ok()
            .and_then(|e| e.eval(&self.locals.borrow().structs, &mut Vec::new()))
            .and_then(|v| v.word());
        let value = if let Some(value) = constant {
            lit(value, span)
        } else {
            let (value, ty, taint) = self.expr_typed(index)?;
            if matches!(ty, ExprType::Known(t) if t.is_signed() || t == crate::types::ScalarType::Bool)
            {
                return Err(invalid(
                    span,
                    "constant array index requires an unsigned integer",
                ));
            }
            self.locals
                .borrow_mut()
                .secret_control(&taint, "constant array lookup");
            value
        };
        if let Some(i) = crate::const_array_loops::constant(&value) {
            if i as usize >= len {
                return Err(invalid(span, "constant array index out of bounds"));
            }
            selection.values = values.into_iter().map(|v| v[i as usize].clone()).collect();
        } else {
            self.record_bounds_trap(span);
            self.array_reads.borrow_mut().push(desugar::assert(
                bin(BinOp::Lt, value.clone(), lit(len as u32, span), span),
                span,
            ));
            selection.index = bin(
                BinOp::Add,
                bin(
                    BinOp::Mul,
                    selection.index.clone(),
                    lit(len as u32, span),
                    span,
                ),
                value,
                span,
            );
            selection.values = values.into_iter().flatten().collect();
        }
        Ok(())
    }

    pub(crate) fn const_record_scalar(&self, node: &Cst) -> Result<Option<Value>, Diagnostic> {
        if !matches!(node.rule, Rule::Place | Rule::ArrayRead | Rule::VariantTag) {
            return Ok(None);
        }
        let Some(selection) = self.const_record_selection(node)? else {
            return Ok(None);
        };
        let span = self.span(node);
        let enum_tags =
            crate::enum_operands::tags(&self.locals.borrow().structs, &selection.values);
        if let Some((key, tags)) = enum_tags {
            let mut value =
                self.const_lookup(crate::types::ScalarType::U32, &tags, selection.index, span)?;
            value.enum_type = Some(crate::enum_operands::EnumType::strict(key));
            return Ok(Some(value));
        }
        let ConstValue::Scalar(ty, _) = &selection.values[0] else {
            return Err(invalid(span, "expected a scalar constant field"));
        };
        let words = selection
            .values
            .iter()
            .map(|v| match v {
                ConstValue::Scalar(_, bits) => Ok(*bits),
                _ => Err(invalid(span, "inconsistent constant field")),
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Some(self.const_lookup(
            *ty,
            &words,
            selection.index,
            span,
        )?))
    }
}

impl Selection {
    fn field(&mut self, field: &Name) -> Result<(), Diagnostic> {
        self.values = self
            .values
            .iter()
            .map(|v| crate::const_records::field(v, field))
            .collect::<Result<_, _>>()?;
        Ok(())
    }
}

pub(crate) fn elements(value: &ConstValue, span: Span) -> Result<Vec<ConstValue>, Diagnostic> {
    match value {
        ConstValue::RecordArray(values) => Ok(values.to_vec()),
        ConstValue::Array(ty, words, dims) => {
            let stride = words.len() / dims[0] as usize;
            Ok(words
                .chunks(stride)
                .map(|words| {
                    if dims.len() == 1 {
                        ConstValue::Scalar(*ty, words[0])
                    } else {
                        ConstValue::Array(*ty, words.into(), dims[1..].to_vec())
                    }
                })
                .collect())
        }
        _ => Err(invalid(span, "index requires a constant array")),
    }
}
