use crate::const_expr::ConstValue;
use crate::engine::Cst;
use crate::enums::VariantFields;
use crate::grammar::Rule;
use crate::params::RawStmt;
use crate::read::{Reader, kids};
use crate::read_expr::Value;
use crate::scoped::{Locals, desugar};
use crate::structs::{FieldKind, StructLayout};
use recant_ast::ast::{BinOp, Name, UpdateOp};
use recant_ast::diag::{Code, Diagnostic};
use recant_ast::span::Span;

type Binding = (Vec<Name>, Vec<RawStmt>);

#[derive(Clone)]
pub(crate) struct EnumType {
    key: String,
    strict: bool,
}

impl EnumType {
    pub(crate) fn strict(key: String) -> Self {
        Self { key, strict: true }
    }

    pub(crate) fn non_strict(key: String) -> Self {
        Self { key, strict: false }
    }

    fn shown(&self) -> &str {
        crate::const_enum_types::bare(&self.key)
    }
}

fn mismatch(span: Span, message: String) -> Diagnostic {
    Diagnostic::new(Code::TypeMismatch, span, message)
}

pub(crate) fn unit_only(layout: &StructLayout, key: &str) -> bool {
    layout
        .types
        .get(key)
        .and_then(|def| def.variants.as_ref())
        .is_some_and(|variants| {
            variants
                .iter()
                .all(|v| matches!(v.fields, VariantFields::Unit))
        })
}

pub(crate) fn tags(layout: &StructLayout, values: &[ConstValue]) -> Option<(String, Vec<u64>)> {
    let ConstValue::Record(key, _) = values.first()? else {
        return None;
    };
    if !unit_only(layout, key) {
        return None;
    }
    let tags = values
        .iter()
        .map(|value| match value {
            ConstValue::Record(owner, fields) if owner == key => match &fields[..] {
                [(_, ConstValue::Scalar(_, tag))] => Some(*tag),
                _ => None,
            },
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;
    Some((key.clone(), tags))
}

pub(crate) fn require_scalar(enum_type: Option<&EnumType>, span: Span) -> Result<(), Diagnostic> {
    match enum_type {
        Some(ty) if ty.strict => Err(mismatch(
            span,
            format!(
                "expected a scalar value, found enum `{0}`; an enum value compares only to another `{0}` with `==` or `!=`",
                ty.shown()
            ),
        )),
        _ => Ok(()),
    }
}

pub(crate) fn scalar(value: Value) -> Result<Value, Diagnostic> {
    require_scalar(value.enum_type.as_ref(), value.lo.span)?;
    Ok(value)
}

pub(crate) fn compare(rule: Rule, a: &Value, b: &Value, span: Span) -> Result<(), Diagnostic> {
    compare_types(rule, a.enum_type.as_ref(), b.enum_type.as_ref(), span)
}

pub(crate) fn compare_types(
    rule: Rule,
    a: Option<&EnumType>,
    b: Option<&EnumType>,
    span: Span,
) -> Result<(), Diagnostic> {
    let (subject, other) = match (a, b) {
        (Some(x), y) if x.strict => (x, y),
        (x, Some(y)) if y.strict => (y, x),
        _ => return Ok(()),
    };
    let equality = rule == Rule::NotEqual
        || crate::read_ops::from_rule::<BinOp>(rule).is_some_and(|op| op == BinOp::Eq);
    if !equality {
        return Err(mismatch(
            span,
            format!(
                "enum `{}` values support only `==` and `!=`",
                subject.shown()
            ),
        ));
    }
    match other {
        Some(other) if other.key == subject.key => Ok(()),
        Some(other) => Err(mismatch(
            span,
            format!(
                "cannot compare enum `{}` with enum `{}`",
                subject.shown(),
                other.shown()
            ),
        )),
        None => Err(mismatch(
            span,
            format!(
                "cannot compare enum `{0}` with a value that is not a `{0}`",
                subject.shown()
            ),
        )),
    }
}

fn instance(locals: &Locals, path: &[Name], indexed: bool) -> Option<String> {
    let source = path.first()?.text.as_str();
    let layout = &locals.structs;
    let bound = locals
        .arm_bindings
        .iter()
        .rev()
        .find(|(name, _, _)| name == source)
        .map(|(_, arg, _)| &arg.kind);
    if let Some(kind) = bound {
        let (crate::params::VarKind::GlobalStruct(ty) | crate::params::VarKind::StructParam(ty)) =
            kind
        else {
            return None;
        };
        if indexed {
            return None;
        }
        return field_type(layout, ty.clone(), &path[1..]);
    }
    let base = match locals.record_slot(source) {
        Some(slot) => slot,
        None if locals.open.iter().any(|o| o.source == source) => return None,
        None => source,
    };
    let mut ty = match locals.struct_params.get(base) {
        Some(ty) => ty.clone(),
        None if locals.scalar_params.contains_key(base)
            || locals.array_params.contains_key(base) =>
        {
            return None;
        }
        None if layout.vars.contains(base) => layout.instances.get(base)?.type_name.clone(),
        None => return None,
    };
    if indexed {
        ty = crate::record_arrays::parts(&ty)?.0.to_owned();
    } else if crate::record_arrays::parts(&ty).is_some() {
        return None;
    }
    field_type(layout, ty, &path[1..])
}

fn field_type(layout: &StructLayout, mut ty: String, path: &[Name]) -> Option<String> {
    for segment in path {
        let def = layout.types.get(&ty)?;
        if def.variants.is_some() {
            return None;
        }
        let field = def.fields.iter().find(|f| f.name == segment.text)?;
        let FieldKind::Struct { type_name } = &field.kind else {
            return None;
        };
        ty = type_name.clone();
    }
    unit_only(layout, &ty).then_some(ty)
}

impl Reader<'_> {
    pub(crate) fn enum_tag_path(
        &self,
        n: &Cst,
    ) -> Result<(Vec<Name>, Option<EnumType>), Diagnostic> {
        let mut path = self.place(n)?;
        let Some(key) = instance(&self.locals.borrow(), &path, false) else {
            return Ok((path, None));
        };
        path.push(Name {
            text: "tag".into(),
            span: self.span(n),
        });
        Ok((path, Some(EnumType::strict(key))))
    }

    pub(crate) fn enum_elem_path(
        &self,
        el: &Cst,
    ) -> Result<(Vec<Name>, Option<EnumType>), Diagnostic> {
        let mut path = self.array_path(el)?;
        if !kids(el, Rule::TupleIndex).is_empty() {
            return Ok((path, None));
        }
        let Some(key) = instance(&self.locals.borrow(), &path, true) else {
            return Ok((path, None));
        };
        path.push(Name {
            text: "tag".into(),
            span: self.span(el),
        });
        Ok((path, Some(EnumType::strict(key))))
    }

    pub(crate) fn enum_operand(&self, n: &Cst) -> Result<Option<Value>, Diagnostic> {
        match n.rule {
            Rule::VariantTag => {
                let (owner, variant) = self.variant_tag(n)?;
                {
                    let locals = self.locals.borrow();
                    let layout = &locals.structs;
                    let assoc = format!(
                        "{}::{}",
                        crate::const_enum_types::bare(&owner.text),
                        variant.text
                    );
                    if layout.consts.contains_key(&assoc)
                        || crate::enums::tag(layout, &owner, &variant).is_none()
                    {
                        return Ok(None);
                    }
                }
                let (expr, ty) = self.fold_word(n, self.const_expr(n)?)?;
                let mut value = Value::word(expr, ty, None);
                value.enum_type = Some(EnumType {
                    key: owner.text,
                    strict: false,
                });
                Ok(Some(value))
            }
            Rule::Place => {
                let mut path = self.place(n)?;
                let mut locals = self.locals.borrow_mut();
                let Some(key) = instance(&locals, &path, false) else {
                    return Ok(None);
                };
                let span = self.span(n);
                let shown = crate::resolve_path::path_text(&path);
                path.push(Name {
                    text: "tag".into(),
                    span,
                });
                let (expr, ty) = locals.read_place(path);
                let taint = match &expr.kind {
                    recant_ast::ast::ExprKind::Var(x) if locals.is_secret(&x.text) => {
                        Some(Name { text: shown, span })
                    }
                    _ => None,
                };
                let mut value = Value::word(expr, ty, taint);
                value.enum_type = Some(EnumType::strict(key));
                Ok(Some(value))
            }
            Rule::ArrayRead => {
                let [el] = kids(n, Rule::ArrayElement)[..] else {
                    return Ok(None);
                };
                let [place] = kids(el, Rule::Place)[..] else {
                    return Ok(None);
                };
                if !kids(el, Rule::TupleIndex).is_empty() {
                    return Ok(None);
                }
                let mut path = self.place(place)?;
                for field in kids(el, Rule::Identifier) {
                    path.push(self.name(field)?);
                }
                let Some(key) = instance(&self.locals.borrow(), &path, true) else {
                    return Ok(None);
                };
                path.push(Name {
                    text: "tag".into(),
                    span: self.span(el),
                });
                let mut value = self.record_array_leaf(el, path, true)?;
                if let Some(taint) = &mut value.taint
                    && let Some(shown) = taint.text.strip_suffix(".tag")
                {
                    taint.text = shown.to_owned();
                }
                value.enum_type = Some(EnumType::strict(key));
                Ok(Some(value))
            }
            _ => Ok(None),
        }
    }

    pub(crate) fn enum_let(
        &self,
        l: &Cst,
        x: &Name,
        value: &Value,
    ) -> Result<Option<Binding>, Diagnostic> {
        let Some(key) = value.enum_type.as_ref().filter(|ty| ty.strict) else {
            return Ok(None);
        };
        if self.scalar_type(l)?.is_some() {
            return Ok(None);
        }
        let slots = self.record_local(x.clone(), &key.key, self.secret(l))?;
        let [tag] = slots.as_slice() else {
            return Err(self.odd(l));
        };
        self.locals
            .borrow_mut()
            .secret_init(tag, "this `let`", [&value.taint, &None]);
        let update = desugar::update(UpdateOp::Xor, tag, value.lo.clone(), self.span(l));
        Ok(Some((slots, vec![update])))
    }
}
