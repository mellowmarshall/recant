use crate::composite_places::Leaf;
use crate::engine::Cst;
use crate::grammar::Rule;
use crate::params::{Arg, VarKind};
use crate::read::{Reader, kids};
use crate::structs::FieldKind;
use crate::types::ScalarType;
use crate::wide64::lit;
use recant_ast::ast::{Expr, Name};
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;

pub(crate) enum Shape {
    Scalar(Leaf, Option<Expr>),
    Record(String, Vec<(String, Shape)>),
    Array(Vec<Shape>),
}

pub(crate) fn mismatch(span: Span) -> Diagnostic {
    Diagnostic::new(
        Code::TypeMismatch,
        span,
        "composite initializer requires an exact matching type, fields, and shape",
    )
}

impl Reader<'_> {
    pub(crate) fn init_shape(&self, node: &Cst) -> Result<Shape, Diagnostic> {
        let mut node = node;
        while !matches!(node.rule, Rule::Place | Rule::ArrayElement) {
            let [child] = node.kids.as_slice() else {
                return Err(mismatch(self.span(node)));
            };
            node = child;
        }
        let place = if node.rule == Rule::ArrayElement {
            kids(node, Rule::Place)[0]
        } else {
            node
        };
        let arg = self.locals.borrow_mut().arg_place(self.place(place)?);
        let mut budget = 4096;
        match &arg.kind {
            VarKind::GlobalStruct(ty) | VarKind::StructParam(ty) => {
                if node.rule == Rule::ArrayElement {
                    let (record, _) =
                        crate::record_arrays::parts(ty).ok_or_else(|| mismatch(self.span(node)))?;
                    if !kids(node, Rule::TupleIndex).is_empty() {
                        return Err(mismatch(self.span(node)));
                    }
                    let mut field_ty = record.to_owned();
                    let mut prefix = Vec::new();
                    for field in kids(node, Rule::Identifier) {
                        let field = self.name(field)?;
                        let locals = self.locals.borrow();
                        let kind = (locals.structs.types.get(&field_ty))
                            .filter(|def| def.variants.is_none())
                            .and_then(|def| def.fields.iter().find(|f| f.name == field.text))
                            .map(|f| f.kind.clone());
                        let Some(FieldKind::Struct { type_name }) = kind else {
                            return Err(mismatch(self.span(node)));
                        };
                        field_ty = type_name;
                        prefix.push(field.text);
                    }
                    let index = self.array_index(node)?;
                    self.record_shape(&arg, &field_ty, &prefix.join("."), Some(index), &mut budget)
                } else {
                    self.record_shape(&arg, ty, "", None, &mut budget)
                }
            }
            VarKind::GlobalArray(len, ty) | VarKind::ArrayParam(len, ty)
                if node.rule == Rule::Place =>
            {
                let dims = if arg.dims.is_empty() {
                    vec![*len]
                } else {
                    arg.dims.clone()
                };
                array_shape(&arg.name, *ty, &dims, 0, &mut budget)
            }
            _ => Err(mismatch(self.span(node))),
        }
    }

    fn record_shape(
        &self,
        arg: &Arg,
        ty: &str,
        prefix: &str,
        index: Option<Expr>,
        budget: &mut usize,
    ) -> Result<Shape, Diagnostic> {
        let span = arg.name.span;
        if let Some((record, size)) = crate::record_arrays::parts(ty) {
            let len: u32 = size.parse().map_err(|_| mismatch(span))?;
            if len as usize > *budget {
                return Err(limit(span));
            }
            return (0..len)
                .map(|i| self.record_shape(arg, record, prefix, Some(lit(i, span)), budget))
                .collect::<Result<Vec<_>, _>>()
                .map(Shape::Array);
        }
        let locals = self.locals.borrow();
        let def = locals.structs.types.get(ty).ok_or_else(|| mismatch(span))?;
        let fields = def.fields.clone();
        drop(locals);
        let mut out = Vec::new();
        for field in fields {
            let rel = if prefix.is_empty() {
                field.name.clone()
            } else {
                format!("{prefix}.{}", field.name)
            };
            let shape = match field.kind {
                FieldKind::Struct { type_name } => {
                    self.record_shape(arg, &type_name, &rel, index.clone(), budget)?
                }
                FieldKind::Array { elem_ty, dims, .. } if index.is_none() => {
                    let name = self.init_leaf_name(arg, &rel, true)?;
                    array_shape(&name, elem_ty, &dims, 0, budget)?
                }
                FieldKind::Scalar(ty) => {
                    consume(budget, ty.words() as usize, span)?;
                    let words = if index.is_some() {
                        vec![self.init_leaf_name(arg, &rel, true)?]
                    } else {
                        (0..ty.words())
                            .map(|lane| {
                                let rel = if ty.is_wide() {
                                    format!(
                                        "{rel}{}",
                                        crate::wide_places::PARAM_LANES[lane as usize]
                                    )
                                } else {
                                    rel.clone()
                                };
                                self.init_leaf_name(arg, &rel, false)
                            })
                            .collect::<Result<Vec<_>, _>>()?
                    };
                    Shape::Scalar(
                        Leaf {
                            words,
                            ty,
                            len: index.as_ref().map(|_| 1),
                        },
                        index.clone(),
                    )
                }
                _ => return Err(mismatch(span)),
            };
            out.push((field.name, shape));
        }
        Ok(Shape::Record(ty.to_owned(), out))
    }

    fn init_leaf_name(&self, arg: &Arg, rel: &str, array: bool) -> Result<Name, Diagnostic> {
        let text = if matches!(arg.kind, VarKind::GlobalStruct(_)) {
            let locals = self.locals.borrow();
            let instance = locals
                .structs
                .instances
                .get(&arg.name.text)
                .ok_or_else(|| mismatch(arg.name.span))?;
            if array {
                instance.arrays.get(rel).map(|a| &a.0)
            } else {
                instance.scalars.get(rel)
            }
            .cloned()
            .ok_or_else(|| mismatch(arg.name.span))?
        } else {
            format!("{}.{rel}", arg.name.text)
        };
        Ok(Name {
            text,
            span: arg.name.span,
        })
    }
}

fn array_shape(
    name: &Name,
    ty: ScalarType,
    dims: &[u32],
    offset: u32,
    budget: &mut usize,
) -> Result<Shape, Diagnostic> {
    let Some((&len, rest)) = dims.split_first() else {
        return Err(mismatch(name.span));
    };
    if len as usize > *budget {
        return Err(limit(name.span));
    }
    let stride: u32 = rest.iter().product();
    let mut out = Vec::new();
    for i in 0..len {
        let index = offset + i * stride;
        out.push(if rest.is_empty() {
            consume(budget, ty.words() as usize, name.span)?;
            Shape::Scalar(
                Leaf {
                    words: vec![name.clone()],
                    ty,
                    len: Some(len),
                },
                Some(lit(index, name.span)),
            )
        } else {
            array_shape(name, ty, rest, index, budget)?
        });
    }
    Ok(Shape::Array(out))
}

fn consume(budget: &mut usize, words: usize, span: Span) -> Result<(), Diagnostic> {
    *budget = budget.checked_sub(words).ok_or_else(|| limit(span))?;
    Ok(())
}

fn limit(span: Span) -> Diagnostic {
    Diagnostic::new(
        Code::TooDeep,
        span,
        "composite initializer exceeds 4096 leaf words",
    )
}
