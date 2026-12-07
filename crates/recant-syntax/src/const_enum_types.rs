use crate::const_expr::ConstValue;
use crate::const_fn::invalid;
use crate::const_record_types::{Shape, named};
use crate::enums::{Field, Variant, VariantFields};
use crate::structs::StructLayout;
use crate::type_alias::{Alias, AliasKind};
use crate::types::ScalarType;
use recant_ast::diag::Diagnostic;
use recant_ast::span::Span;

pub(crate) struct Resolved<'a> {
    pub(crate) key: String,
    pub(crate) tag: u32,
    pub(crate) variant: &'a Variant,
}

pub(crate) fn is_enum(key: &str) -> bool {
    key.starts_with("enum ")
}

pub(crate) fn bare(key: &str) -> &str {
    key.strip_prefix("enum ").unwrap_or(key)
}

pub(crate) fn owner_key(layout: &StructLayout, owner: &str) -> Option<String> {
    let owner = bare(owner);
    let owner = match layout.aliases.get(owner) {
        Some(Alias {
            kind: AliasKind::Named(target, _),
            ..
        }) => bare(target),
        _ => owner,
    };
    let key = crate::enums::type_key(owner);
    layout
        .types
        .get(&key)
        .is_some_and(|def| def.variants.is_some())
        .then_some(key)
}

pub(crate) fn split(path: &str) -> Option<(&str, &str)> {
    path.rsplit_once("::")
}

pub(crate) fn variant<'a>(
    layout: &'a StructLayout,
    owner: &str,
    name: &str,
) -> Option<Resolved<'a>> {
    let key = owner_key(layout, owner)?;
    let variants = layout.types.get(&key)?.variants.as_ref()?;
    let tag = variants.iter().position(|v| v.name == name)?;
    Some(Resolved {
        key,
        tag: tag as u32,
        variant: &variants[tag],
    })
}

pub(crate) fn unknown(owner: &str, name: &str, span: Span) -> Diagnostic {
    invalid(
        span,
        format!("unknown variant `{name}` of enum `{}`", bare(owner)),
    )
}

pub(crate) fn not_a_struct(key: &str, span: Span) -> Diagnostic {
    invalid(
        span,
        format!(
            "enum `{}` is not a struct; build its values from its variants",
            bare(key)
        ),
    )
}

pub(crate) fn no_const_args(given: bool, span: Span) -> Result<(), Diagnostic> {
    if given {
        Err(invalid(span, "an enum variant takes no const arguments"))
    } else {
        Ok(())
    }
}

pub(crate) fn fields(variant: &Variant) -> Vec<(Option<&str>, &Field)> {
    match &variant.fields {
        VariantFields::Unit => Vec::new(),
        VariantFields::Tuple(fields) => fields.iter().map(|f| (None, f)).collect(),
        VariantFields::Record(fields) => {
            fields.iter().map(|(n, f)| (Some(n.as_str()), f)).collect()
        }
    }
}

pub(crate) fn field_shape(
    field: &Field,
    layout: &StructLayout,
    span: Span,
) -> Result<Shape, Diagnostic> {
    match &field.record {
        Some(name) => named(name, layout, span, 0),
        None => Ok(Shape::Scalar(field.ty)),
    }
}

pub(crate) fn pack(value: &ConstValue, out: &mut Vec<u32>) -> bool {
    match value {
        ConstValue::Scalar(ty, bits) => {
            out.push(*bits as u32);
            if ty.is_wide() {
                out.push((*bits >> 32) as u32);
            }
            true
        }
        ConstValue::Record(_, fields) => fields.iter().all(|(_, value)| pack(value, out)),
        _ => false,
    }
}

fn unpack(shape: &Shape, words: &mut impl Iterator<Item = u32>) -> Option<ConstValue> {
    match shape {
        Shape::Scalar(ty) => {
            let low = u64::from(words.next()?);
            let high = if ty.is_wide() {
                u64::from(words.next()?)
            } else {
                0
            };
            Some(ConstValue::Scalar(*ty, low | high << 32))
        }
        Shape::Record(key, fields) => Some(ConstValue::Record(
            key.clone(),
            fields
                .iter()
                .map(|(name, shape)| Some((name.clone(), unpack(shape, words)?)))
                .collect::<Option<Vec<_>>>()?
                .into(),
        )),
        _ => None,
    }
}

pub(crate) fn build(
    layout: &StructLayout,
    key: &str,
    tag: u32,
    words: &[u32],
) -> Option<ConstValue> {
    let def = layout.types.get(key)?;
    def.variants.as_ref()?;
    if words.len() >= def.fields.len() {
        return None;
    }
    Some(ConstValue::Record(
        key.to_owned(),
        def.fields
            .iter()
            .enumerate()
            .map(|(i, field)| {
                let value = if i == 0 {
                    ConstValue::Scalar(ScalarType::U32, u64::from(tag))
                } else {
                    let word = words.get(i - 1).copied().unwrap_or(0);
                    ConstValue::Scalar(ScalarType::Word, u64::from(word))
                };
                (field.name.clone(), value)
            })
            .collect(),
    ))
}

pub(crate) fn unit_like(key: &str, fields: &[(String, ConstValue)], tag: u32) -> ConstValue {
    ConstValue::Record(
        key.to_owned(),
        fields
            .iter()
            .enumerate()
            .map(|(i, (name, _))| {
                let value = if i == 0 {
                    ConstValue::Scalar(ScalarType::U32, u64::from(tag))
                } else {
                    ConstValue::Scalar(ScalarType::Word, 0)
                };
                (name.clone(), value)
            })
            .collect(),
    )
}

pub(crate) struct Decoded<'a> {
    pub(crate) key: &'a str,
    pub(crate) tag: u32,
    pub(crate) variant: &'a Variant,
    words: Vec<u32>,
}

pub(crate) fn decode<'a>(layout: &'a StructLayout, value: &'a ConstValue) -> Option<Decoded<'a>> {
    let ConstValue::Record(key, fields) = value else {
        return None;
    };
    let variants = layout.types.get(key)?.variants.as_ref()?;
    let mut words = fields.iter().map(|(_, value)| match value {
        ConstValue::Scalar(_, bits) => Some(*bits as u32),
        _ => None,
    });
    let tag = words.next()??;
    Some(Decoded {
        key,
        tag,
        variant: variants.get(tag as usize)?,
        words: words.collect::<Option<_>>()?,
    })
}

impl Decoded<'_> {
    pub(crate) fn payload(
        &self,
        layout: &StructLayout,
        span: Span,
    ) -> Result<Vec<ConstValue>, Diagnostic> {
        fields(self.variant)
            .into_iter()
            .map(|(_, field)| {
                let shape = field_shape(field, layout, span)?;
                let mut words = self.words.iter().skip(field.offset).copied();
                unpack(&shape, &mut words).ok_or_else(|| invalid(span, "invalid enum payload"))
            })
            .collect()
    }
}

pub(crate) fn strip_tags(value: ConstValue) -> ConstValue {
    fn tagged(value: &ConstValue) -> bool {
        match value {
            ConstValue::Tag(..) => true,
            ConstValue::Record(_, fields) => fields.iter().any(|(_, v)| tagged(v)),
            ConstValue::RecordArray(values) => values.iter().any(tagged),
            _ => false,
        }
    }
    if !tagged(&value) {
        return value;
    }
    match value {
        ConstValue::Tag(_, tag) => ConstValue::Word(tag),
        ConstValue::Record(key, fields) => ConstValue::Record(
            key,
            fields
                .iter()
                .map(|(n, v)| (n.clone(), strip_tags(v.clone())))
                .collect(),
        ),
        ConstValue::RecordArray(values) => {
            ConstValue::RecordArray(values.iter().cloned().map(strip_tags).collect())
        }
        value => value,
    }
}

pub(crate) fn display(layout: &StructLayout, value: &ConstValue, depth: usize) -> Option<String> {
    let decoded = decode(layout, value)?;
    let payload = decoded.payload(layout, Span::default()).ok()?;
    let name = format!("{}::{}", bare(decoded.key), decoded.variant.name);
    let labels = fields(decoded.variant);
    let values = crate::const_values::sequence(payload.len(), |i| {
        let value = crate::const_values::display(layout, &payload[i], depth + 1);
        match labels[i].0 {
            Some(label) => format!("{label}: {value}"),
            None => value,
        }
    });
    Some(match &decoded.variant.fields {
        VariantFields::Unit => name,
        VariantFields::Tuple(_) => format!("{name}({values})"),
        VariantFields::Record(_) => format!("{name} {{ {values} }}"),
    })
}
