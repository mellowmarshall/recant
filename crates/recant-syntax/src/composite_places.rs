use crate::engine::Cst;
use crate::grammar::Rule;
use crate::params::{Arg, VarKind};
use crate::read::Reader;
use crate::structs::FieldKind;
use crate::types::ScalarType;
use recant_ast::ast::Name;
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;

pub(crate) struct Composite {
    kind: CompositeKind,
    dims: Vec<u32>,
    pub(crate) leaves: Vec<Leaf>,
    pub(crate) has_enum: bool,
}

#[derive(PartialEq)]
enum CompositeKind {
    Array(ScalarType),
    Simd(ScalarType),
    RecordArray(String),
    Record(String),
}

pub(crate) struct Leaf {
    pub(crate) words: Vec<Name>,
    pub(crate) ty: ScalarType,
    pub(crate) len: Option<u32>,
}

impl Composite {
    pub(crate) fn check_constant(
        &self,
        value: &crate::const_expr::ConstValue,
        span: Span,
    ) -> Result<(), Diagnostic> {
        use crate::const_expr::ConstValue;
        let matches = match (&self.kind, value) {
            (CompositeKind::Record(a), ConstValue::Record(b, _)) => a == b,
            (CompositeKind::RecordArray(a), ConstValue::RecordArray(values)) => {
                self.dims == vec![values.len() as u32]
                    && matches!(&values[0], ConstValue::Record(b, _) if a == b)
            }
            _ => false,
        };
        if matches && !self.has_enum {
            Ok(())
        } else {
            Err(Diagnostic::new(
                Code::TypeMismatch,
                span,
                "constant composite operand types differ",
            ))
        }
    }

    pub(crate) fn is_tuple(&self) -> bool {
        matches!(&self.kind, CompositeKind::Record(name) if name.starts_with('('))
    }

    pub(crate) fn is_array(&self) -> bool {
        !matches!(self.kind, CompositeKind::Record(_))
    }

    pub(crate) fn overlaps(&self, other: &Self) -> bool {
        let names: std::collections::HashSet<_> = self
            .leaves
            .iter()
            .flat_map(|l| l.words.iter().map(|n| &n.text))
            .collect();
        other
            .leaves
            .iter()
            .any(|l| l.words.iter().any(|n| names.contains(&n.text)))
    }

    pub(crate) fn check_match(&self, other: &Self, span: Span) -> Result<(), Diagnostic> {
        if self.is_array() && other.is_array() && self.dims != other.dims {
            return Err(Diagnostic::new(
                Code::ArraySize,
                span,
                "composite array shapes differ",
            ));
        }
        if self.kind != other.kind || self.leaves.len() != other.leaves.len() {
            return Err(Diagnostic::new(
                Code::TypeMismatch,
                span,
                "composite operand types differ",
            ));
        }
        self.check_size(span)
    }

    pub(crate) fn check_size(&self, span: Span) -> Result<(), Diagnostic> {
        let words = self.leaves.iter().fold(0u64, |n, l| {
            n.saturating_add(u64::from(l.len.unwrap_or(1)) * u64::from(l.ty.words()))
        });
        if words > 4096 {
            return Err(Diagnostic::new(
                Code::TooDeep,
                span,
                "composite operation exceeds 4096 leaf words",
            ));
        }
        Ok(())
    }
}

impl Reader<'_> {
    pub(crate) fn whole_composite(&self, node: &Cst) -> Result<Option<Composite>, Diagnostic> {
        let arg = self.locals.borrow_mut().arg_place(self.place(node)?);
        let mut value = Composite {
            kind: CompositeKind::Record(String::new()),
            dims: arg.dims.clone(),
            leaves: Vec::new(),
            has_enum: false,
        };
        match &arg.kind {
            VarKind::GlobalArray(len, ty) | VarKind::ArrayParam(len, ty) => {
                let is_simd = {
                    let locals = self.locals.borrow();
                    locals.simd.is_simd_arg(
                        &arg,
                        |base| locals.struct_params.get(base).map(String::as_str),
                        &locals.structs,
                    )
                };
                value.kind = if is_simd {
                    CompositeKind::Simd(*ty)
                } else {
                    CompositeKind::Array(*ty)
                };
                value.leaves.push(Leaf {
                    words: vec![arg.name],
                    ty: *ty,
                    len: Some(*len),
                });
            }
            VarKind::GlobalStruct(ty) | VarKind::StructParam(ty) => {
                value.kind = if let Some((record, size)) = crate::record_arrays::parts(ty) {
                    let len = size.parse().map_err(|_| {
                        Diagnostic::new(
                            Code::ArraySize,
                            arg.name.span,
                            "unresolved record array length",
                        )
                    })?;
                    value.dims = vec![len];
                    CompositeKind::RecordArray(record.to_owned())
                } else {
                    CompositeKind::Record(ty.clone())
                };
                self.composite_leaves(&arg, ty, "", &mut value)?;
            }
            _ => return Ok(None),
        }
        Ok(Some(value))
    }

    fn composite_leaves(
        &self,
        arg: &Arg,
        ty: &str,
        prefix: &str,
        value: &mut Composite,
    ) -> Result<(), Diagnostic> {
        let locals = self.locals.borrow();
        let invalid =
            || Diagnostic::new(Code::StructKind, arg.name.span, "invalid composite layout");
        let def = locals.structs.types.get(ty).ok_or_else(invalid)?;
        value.has_enum |= def.variants.is_some();
        let fields = def.fields.clone();
        drop(locals);
        for field in fields {
            let rel = if prefix.is_empty() {
                field.name
            } else {
                format!("{prefix}.{}", field.name)
            };
            if let FieldKind::Struct { type_name } = &field.kind {
                self.composite_leaves(arg, type_name, &rel, value)?;
                continue;
            }
            let (ty, len) = match field.kind {
                FieldKind::Scalar(ty) => (ty, None),
                FieldKind::Array { elem_ty, len, .. } => (elem_ty, Some(len)),
                _ => return Err(invalid()),
            };
            let locals = self.locals.borrow();
            let mut words = Vec::new();
            for lane in 0..if len.is_some() { 1 } else { ty.words() } {
                let rel = if len.is_none() && ty.is_wide() {
                    format!("{rel}{}", crate::wide_places::PARAM_LANES[lane as usize])
                } else {
                    rel.clone()
                };
                let text = if matches!(arg.kind, VarKind::GlobalStruct(_)) {
                    let inst = locals
                        .structs
                        .instances
                        .get(&arg.name.text)
                        .ok_or_else(invalid)?;
                    if len.is_some() {
                        inst.arrays.get(&rel).map(|a| &a.0)
                    } else {
                        inst.scalars.get(&rel)
                    }
                    .ok_or_else(invalid)?
                    .clone()
                } else {
                    format!("{}.{rel}", arg.name.text)
                };
                words.push(Name {
                    text,
                    span: arg.name.span,
                });
            }
            value.leaves.push(Leaf { words, ty, len });
        }
        Ok(())
    }
}

pub(crate) fn bare_place(node: &Cst) -> Option<&Cst> {
    if node.rule == Rule::Place {
        Some(node)
    } else if let [child] = node.kids.as_slice() {
        bare_place(child)
    } else {
        None
    }
}
