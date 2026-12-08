#![doc = "Typed scalar and one-dimensional array constant values for host exports."]
use crate::const_expr::ConstValue;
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

#[doc = "An evaluated scalar or one-dimensional scalar array constant."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypedConst {
    #[doc = "The constant's source name."]
    pub name: String,
    #[doc = "The element type."]
    pub ty: ConstType,
    #[doc = "The element values as exact integers; booleans are 0 or 1."]
    pub values: Vec<i128>,
    #[doc = "Whether the constant is an array rather than a scalar."]
    pub array: bool,
}

fn kind(ty: ScalarType) -> ConstType {
    match ty {
        ScalarType::Bool => ConstType::Bool,
        ScalarType::I8 => ConstType::I8,
        ScalarType::U8 => ConstType::U8,
        ScalarType::I16 => ConstType::I16,
        ScalarType::U16 => ConstType::U16,
        ScalarType::I32 => ConstType::I32,
        ScalarType::U32 | ScalarType::Word => ConstType::U32,
        ScalarType::I64 => ConstType::I64,
        ScalarType::U64 => ConstType::U64,
    }
}

fn exact(ty: ScalarType, value: u64) -> i128 {
    match ty {
        ScalarType::Bool => i128::from(value != 0),
        ScalarType::I64 => i128::from(value as i64),
        ScalarType::U64 => i128::from(value),
        t if t.is_signed() => i128::from(value as u32 as i32),
        _ => i128::from(value as u32),
    }
}

impl TypedConst {
    pub(crate) fn new(name: String, value: &ConstValue) -> Option<Self> {
        let (ty, values, array) = match value {
            ConstValue::Word(v) => (ConstType::U32, vec![i128::from(*v)], false),
            ConstValue::Wide(v) => (ConstType::U64, vec![i128::from(*v)], false),
            ConstValue::Scalar(ty, v) => (kind(*ty), vec![exact(*ty, *v)], false),
            ConstValue::Bytes(bytes) => (
                ConstType::U8,
                bytes.iter().map(|b| i128::from(*b)).collect(),
                true,
            ),
            ConstValue::Array(ty, values, dims) if dims.len() == 1 => (
                kind(*ty),
                values.iter().map(|v| exact(*ty, *v)).collect(),
                true,
            ),
            _ => return None,
        };
        Some(Self {
            name,
            ty,
            values,
            array,
        })
    }
}
