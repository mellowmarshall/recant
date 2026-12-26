#![doc = "Typed scalar, array, tuple, struct, and unit enum constant values for host exports."]
use crate::const_expr::ConstValue;
use crate::enums::VariantFields;
use crate::structs::StructLayout;
use crate::types::ScalarType;

#[doc = "The scalar element type of an exported constant."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConstType {
    #[doc = "A boolean."]
    Bool,
    #[doc = "A signed 8-bit integer."]
    I8,
    #[doc = "An unsigned 8-bit integer."]
    U8,
    #[doc = "A signed 16-bit integer."]
    I16,
    #[doc = "An unsigned 16-bit integer."]
    U16,
    #[doc = "A signed 32-bit integer."]
    I32,
    #[doc = "An unsigned 32-bit integer or untyped word."]
    U32,
    #[doc = "A signed 64-bit integer."]
    I64,
    #[doc = "An unsigned 64-bit integer."]
    U64,
}

#[doc = "The host-visible type of an exported constant."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConstShape {
    #[doc = "A scalar."]
    Scalar(ConstType),
    #[doc = "A non-empty fixed-length array of one element shape."]
    Array(Box<ConstShape>, usize),
    #[doc = "A tuple of positional element shapes."]
    Tuple(Vec<ConstShape>),
    #[doc = "A named struct with its fields in declaration order."]
    Struct(String, Vec<(String, ConstShape)>),
    #[doc = "A unit-only enum, exported as its `u32` tag."]
    Enum(String),
}

#[doc = "The value of an exported constant, laid out along its [`ConstShape`]."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConstData {
    #[doc = "An exact scalar; booleans are 0 or 1."]
    Scalar(i128),
    #[doc = "Array elements, tuple elements, or struct fields in order."]
    Items(Vec<ConstData>),
    #[doc = "A unit enum variant name and its tag."]
    Tag(String, u32),
}

#[doc = "An evaluated constant with its host-visible type."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypedConst {
    #[doc = "The constant's source name."]
    pub name: String,
    #[doc = "The host-visible type."]
    pub shape: ConstShape,
    #[doc = "The value."]
    pub data: ConstData,
}

fn kind(ty: ScalarType) -> ConstType {
    match ty {
        ScalarType::Bool => ConstType::Bool,
        ScalarType::I8 => ConstType::I8,
        ScalarType::U8 => ConstType::U8,
        ScalarType::I16 => ConstType::I16,
        ScalarType::U16 => ConstType::U16,
        ScalarType::I32 | ScalarType::Q16 => ConstType::I32,
        ScalarType::U32 | ScalarType::Word => ConstType::U32,
        ScalarType::I64 | ScalarType::Q32 => ConstType::I64,
        ScalarType::U64 => ConstType::U64,
    }
}

fn exact(ty: ScalarType, value: u64) -> i128 {
    match ty {
        ScalarType::Bool => i128::from(value != 0),
        ScalarType::I64 | ScalarType::Q32 => i128::from(value as i64),
        ScalarType::U64 => i128::from(value),
        t if t.is_signed() => i128::from(value as u32 as i32),
        _ => i128::from(value as u32),
    }
}

fn scalars(ty: ScalarType, values: &[u64], dims: &[u32]) -> Option<(ConstShape, ConstData)> {
    let Some((&len, rest)) = dims.split_first() else {
        let value = *values.first()?;
        return Some((
            ConstShape::Scalar(kind(ty)),
            ConstData::Scalar(exact(ty, value)),
        ));
    };
    let len = len as usize;
    let stride = values.len().checked_div(len)?;
    if len == 0 || stride == 0 || stride * len != values.len() {
        return None;
    }
    let items = values
        .chunks(stride)
        .map(|chunk| scalars(ty, chunk, rest))
        .collect::<Option<Vec<_>>>()?;
    array(items)
}

fn array(items: Vec<(ConstShape, ConstData)>) -> Option<(ConstShape, ConstData)> {
    let shape = items.first()?.0.clone();
    if items.iter().any(|(s, _)| *s != shape) {
        return None;
    }
    let len = items.len();
    let data = items.into_iter().map(|(_, d)| d).collect();
    Some((
        ConstShape::Array(Box::new(shape), len),
        ConstData::Items(data),
    ))
}

fn tag(layout: &StructLayout, key: &str, value: u32) -> Option<(ConstShape, ConstData)> {
    if !crate::const_enum_types::is_enum(key) {
        return None;
    }
    let variants = layout.types.get(key)?.variants.as_ref()?;
    if !variants
        .iter()
        .all(|v| matches!(v.fields, VariantFields::Unit))
    {
        return None;
    }
    let variant = variants.get(value as usize)?.name.clone();
    Some((
        ConstShape::Enum(crate::const_enum_types::bare(key).to_owned()),
        ConstData::Tag(variant, value),
    ))
}

fn record(
    layout: &StructLayout,
    key: &str,
    fields: &[(String, ConstValue)],
) -> Option<(ConstShape, ConstData)> {
    if crate::const_enum_types::is_enum(key) {
        let [(_, ConstValue::Scalar(_, value))] = fields else {
            return None;
        };
        return tag(layout, key, u32::try_from(*value).ok()?);
    }
    if fields.is_empty() {
        return None;
    }
    let mut shapes = Vec::with_capacity(fields.len());
    let mut data = Vec::with_capacity(fields.len());
    for (field, value) in fields {
        let (shape, value) = typed(layout, value)?;
        shapes.push((field.clone(), shape));
        data.push(value);
    }
    let shape = if key.is_empty() || key.starts_with('(') {
        ConstShape::Tuple(shapes.into_iter().map(|(_, s)| s).collect())
    } else {
        ConstShape::Struct(key.to_owned(), shapes)
    };
    Some((shape, ConstData::Items(data)))
}

fn typed(layout: &StructLayout, value: &ConstValue) -> Option<(ConstShape, ConstData)> {
    match value {
        ConstValue::Word(v) => scalars(ScalarType::U32, &[u64::from(*v)], &[]),
        ConstValue::Wide(v) => scalars(ScalarType::U64, &[*v], &[]),
        ConstValue::Scalar(ty, v) => scalars(*ty, &[*v], &[]),
        ConstValue::Bytes(bytes) => {
            let values: Vec<u64> = bytes.iter().map(|b| u64::from(*b)).collect();
            scalars(ScalarType::U8, &values, &[bytes.len() as u32])
        }
        ConstValue::Array(ty, values, dims) => scalars(*ty, values, dims),
        ConstValue::RecordArray(values) => array(
            values
                .iter()
                .map(|v| typed(layout, v))
                .collect::<Option<_>>()?,
        ),
        ConstValue::Record(key, fields) => record(layout, key, fields),
        ConstValue::Tag(key, value) => tag(layout, key, *value),
        ConstValue::Integer(_) | ConstValue::SymbolicArray(..) => None,
    }
}

impl TypedConst {
    pub(crate) fn new(name: String, value: &ConstValue, layout: &StructLayout) -> Option<Self> {
        let (shape, data) = typed(layout, value)?;
        Some(Self { name, shape, data })
    }
}
