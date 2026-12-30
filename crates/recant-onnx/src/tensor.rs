//! The ONNX `TensorProto` (field numbers of `onnx/onnx.proto`, onnx
//! 1.23.2): its dims, its data type and its data, read only from the field
//! its data type uses.
//!
//! The data of an `INT8`, `UINT8` or `INT32` tensor is `raw_data` (9) or
//! `int32_data` (5), each value in its type's range; of an `INT64` tensor
//! `raw_data` or `int64_data` (7); of a `FLOAT` tensor `raw_data` or
//! `float_data` (4). Any other field holding data (`string_data`,
//! `double_data`, `uint64_data`), two data fields at once, data outside the
//! file (`external_data`, `data_location = EXTERNAL`) and segments are
//! refused. A tensor holds at most [`MAX_ELEMENTS`] elements in at most
//! [`MAX_DIMS`] dims, checked before its values are decoded, so memory
//! stays a small multiple of the input.

use crate::ImportError;
use crate::wire::{Field, Reader, WireError, fixed32s, varints};

/// `TensorProto.DataType.FLOAT`.
pub const FLOAT: i32 = 1;
/// `TensorProto.DataType.UINT8`.
pub const UINT8: i32 = 2;
/// `TensorProto.DataType.INT8`.
pub const INT8: i32 = 3;
/// `TensorProto.DataType.INT32`.
pub const INT32: i32 = 6;
/// `TensorProto.DataType.INT64`.
pub const INT64: i32 = 7;
#[doc = "`TensorProto.DataType.BOOL`."]
pub const BOOL: i32 = 9;

/// The most elements one tensor holds: 2^20 (the ROM holds at most as
/// many words, `emit::MAX_ROM_WORDS`).
pub const MAX_ELEMENTS: usize = 1 << 20;
/// The most dims of a tensor or a value's shape.
pub const MAX_DIMS: usize = 8;

/// A `TensorProto`'s data, as the file holds it.
#[derive(Clone, Debug, PartialEq)]
pub enum Data {
    /// No data field.
    Empty,
    /// `raw_data` (9): little-endian elements.
    Raw(Vec<u8>),
    /// `int32_data` (5).
    Int32(Vec<i64>),
    /// `int64_data` (7).
    Int64(Vec<i64>),
    /// `float_data` (4): `f32` bit patterns.
    Floats(Vec<u32>),
}

/// A `TensorProto`.
#[derive(Clone, Debug, PartialEq)]
pub struct Tensor {
    /// `name` (8).
    pub name: String,
    /// `dims` (1).
    pub dims: Vec<i64>,
    /// `data_type` (2).
    pub dtype: i32,
    /// The data.
    pub data: Data,
}

impl Tensor {
    /// The element count its dims give, refused when a dim is negative or
    /// the count passes [`MAX_ELEMENTS`].
    pub fn count(&self) -> Result<usize, ImportError> {
        self.dims.iter().try_fold(1usize, |n, d| {
            usize::try_from(*d)
                .ok()
                .and_then(|d| n.checked_mul(d))
                .filter(|n| *n <= MAX_ELEMENTS)
                .ok_or_else(|| self.bad("dims are negative or hold too many elements"))
        })
    }

    fn bad(&self, why: &'static str) -> ImportError {
        ImportError::Tensor {
            tensor: self.name.clone(),
            why,
        }
    }

    /// Its elements as integers: `INT8`, `UINT8`, `INT32` or `INT64`.
    pub fn ints(&self) -> Result<Vec<i64>, ImportError> {
        let n = self.count()?;
        let (size, lo, hi) = match self.dtype {
            INT8 => (1, -128, 127),
            UINT8 => (1, 0, 255),
            INT32 => (4, i64::from(i32::MIN), i64::from(i32::MAX)),
            INT64 => (8, i64::MIN, i64::MAX),
            d => return Err(self.dtype_error(d)),
        };
        let out: Vec<i64> = match (&self.data, self.dtype) {
            (Data::Empty, _) if n == 0 => Vec::new(),
            (Data::Raw(b), _) if b.len() == n * size => b
                .chunks_exact(size)
                .map(|c| match self.dtype {
                    INT8 => i64::from(c[0] as i8),
                    UINT8 => i64::from(c[0]),
                    INT32 => i64::from(i32::from_le_bytes([c[0], c[1], c[2], c[3]])),
                    _ => i64::from_le_bytes([c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7]]),
                })
                .collect(),
            (Data::Int32(v), INT8 | UINT8 | INT32) | (Data::Int64(v), INT64) => {
                if v.iter().any(|x| *x < lo || *x > hi) {
                    return Err(self.bad("a value is outside its data type's range"));
                }
                v.clone()
            }
            _ => return Err(self.bad("data is not in the field its data type uses")),
        };
        self.counted(out)
    }

    /// Its elements as `f32`: `FLOAT` only.
    pub fn floats(&self) -> Result<Vec<f32>, ImportError> {
        if self.dtype != FLOAT {
            return Err(self.dtype_error(self.dtype));
        }
        let n = self.count()?;
        let out: Vec<f32> = match &self.data {
            Data::Empty if n == 0 => Vec::new(),
            Data::Raw(b) if b.len() == n * 4 => b
                .as_chunks::<4>()
                .0
                .iter()
                .map(|c| f32::from_le_bytes(*c))
                .collect(),
            Data::Floats(v) => v.iter().map(|w| f32::from_bits(*w)).collect(),
            _ => return Err(self.bad("data is not in the field its data type uses")),
        };
        self.counted(out)
    }

    #[doc = "Its elements as booleans: `BOOL` only."]
    pub fn bools(&self) -> Result<Vec<bool>, ImportError> {
        if self.dtype != BOOL {
            return Err(self.dtype_error(self.dtype));
        }
        let n = self.count()?;
        let out: Vec<bool> = match &self.data {
            Data::Empty if n == 0 => Vec::new(),
            Data::Raw(b) if b.len() == n => {
                let mut res = Vec::with_capacity(n);
                for &v in b {
                    match v {
                        0 => res.push(false),
                        1 => res.push(true),
                        _ => return Err(self.bad("boolean value is not 0 or 1")),
                    }
                }
                res
            }
            Data::Int32(v) => {
                let mut res = Vec::with_capacity(v.len());
                for &x in v {
                    match x {
                        0 => res.push(false),
                        1 => res.push(true),
                        _ => return Err(self.bad("boolean value is not 0 or 1")),
                    }
                }
                res
            }
            _ => return Err(self.bad("data is not in the field its data type uses")),
        };
        self.counted(out)
    }

    fn counted<T>(&self, v: Vec<T>) -> Result<Vec<T>, ImportError> {
        match v.len() == self.count()? {
            true => Ok(v),
            false => Err(self.bad("element count differs from its dims")),
        }
    }

    fn dtype_error(&self, dtype: i32) -> ImportError {
        ImportError::Dtype {
            tensor: self.name.clone(),
            dtype,
        }
    }
}

/// The error of a malformed message `message`.
pub(crate) fn wire(message: &'static str) -> impl Fn(WireError) -> ImportError {
    move |error| ImportError::Wire { message, error }
}

/// A string field, refused unless it is UTF-8 (a lossy reading would give
/// two different names the same text).
pub(crate) fn text(f: &Field<'_>, message: &'static str) -> Result<String, ImportError> {
    let b = f.bytes().map_err(wire(message))?;
    String::from_utf8(b.to_vec()).map_err(|_| ImportError::Utf8 { message, at: f.at })
}

/// An int64 or int32 field.
pub(crate) fn int(f: &Field<'_>, message: &'static str) -> Result<i64, ImportError> {
    Ok(f.varint().map_err(wire(message))? as i64)
}

/// An int32 or enum field, refused when the varint passes i32.
pub(crate) fn int32(f: &Field<'_>, message: &'static str) -> Result<i32, ImportError> {
    let v = int(f, message)?;
    i32::try_from(v).map_err(|_| ImportError::Wire {
        message,
        error: WireError::Mismatch(f.number, f.at),
    })
}

/// Decode a `TensorProto`.
pub(crate) fn tensor(buf: &[u8]) -> Result<Tensor, ImportError> {
    const T: &str = "TensorProto";
    let mut t = Tensor {
        name: String::new(),
        dims: Vec::new(),
        dtype: 0,
        data: Data::Empty,
    };
    let (mut dims, mut i32s, mut i64s, mut floats) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let mut raw = None;
    let (mut external, mut segment, mut other) = (false, false, false);
    for f in Reader::new(buf).map_err(wire(T))? {
        let f = f.map_err(wire(T))?;
        match f.number {
            1 => varints(&f, &mut dims, MAX_DIMS).map_err(wire(T))?,
            2 => t.dtype = int32(&f, T)?,
            3 => segment = true,
            4 => fixed32s(&f, &mut floats, MAX_ELEMENTS).map_err(wire(T))?,
            5 => varints(&f, &mut i32s, MAX_ELEMENTS).map_err(wire(T))?,
            7 => varints(&f, &mut i64s, MAX_ELEMENTS).map_err(wire(T))?,
            8 => t.name = text(&f, T)?,
            9 if raw.is_none() => {
                let b = f.bytes().map_err(wire(T))?;
                if b.len() > MAX_ELEMENTS * 8 {
                    return Err(ImportError::TooMany {
                        what: "raw tensor bytes",
                        limit: MAX_ELEMENTS * 8,
                    });
                }
                raw = Some(b.to_vec());
            }
            6 | 9 | 10 | 11 => other = true,
            13 => external = true,
            14 => external |= int32(&f, T)? == 1,
            _ => {}
        }
    }
    t.dims = dims.into_iter().map(|d| d as i64).collect();
    if external {
        return Err(ImportError::ExternalData { tensor: t.name });
    }
    if segment {
        return Err(t.bad("segmented tensors are not read"));
    }
    let fields = [
        raw.is_some(),
        !i32s.is_empty(),
        !i64s.is_empty(),
        !floats.is_empty(),
    ];
    if other || fields.iter().filter(|f| **f).count() > 1 {
        return Err(t.bad("data in more than one field, or in a field the importer does not read"));
    }
    let as_i64 = |v: Vec<u64>| v.into_iter().map(|x| x as i64).collect();
    t.data = match (raw, i32s.is_empty(), i64s.is_empty(), floats.is_empty()) {
        (Some(r), ..) => Data::Raw(r),
        (None, false, _, _) => Data::Int32(as_i64(i32s)),
        (None, _, false, _) => Data::Int64(as_i64(i64s)),
        (None, _, _, false) => Data::Floats(floats),
        _ => Data::Empty,
    };
    Ok(t)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn varint(mut v: u64, out: &mut Vec<u8>) {
        while v >= 0x80 {
            out.push(v as u8 | 0x80);
            v >>= 7;
        }
        out.push(v as u8);
    }

    #[test]
    fn tensor_rejects_truncated_dtype_varint() {
        let encode = |v: u64| {
            let mut buf = Vec::new();
            varint(2 << 3, &mut buf);
            varint(v, &mut buf);
            buf
        };
        let ok = tensor(&encode(INT8 as u64)).expect("valid dtype");
        assert_eq!(ok.dtype, INT8);
        for bad in [(1u64 << 32) | INT8 as u64, (1u64 << 63) | INT8 as u64] {
            let res = tensor(&encode(bad));
            assert_eq!(
                res,
                Err(ImportError::Wire {
                    message: "TensorProto",
                    error: WireError::Mismatch(2, 0),
                })
            );
        }
    }

    #[test]
    fn tensor_rejects_oversized_raw_data_before_copy() {
        let len = MAX_ELEMENTS * 8 + 1;
        let mut buf = Vec::with_capacity(len + 16);
        varint((9 << 3) | 2, &mut buf);
        varint(len as u64, &mut buf);
        buf.resize(buf.len() + len, 0);
        let res = tensor(&buf);
        assert_eq!(
            res,
            Err(ImportError::TooMany {
                what: "raw tensor bytes",
                limit: MAX_ELEMENTS * 8,
            })
        );
    }

    #[test]
    fn tensor_rejects_truncated_data_location_varint() {
        let mut buf = Vec::new();
        varint(14 << 3, &mut buf);
        varint((1u64 << 32) | 1, &mut buf);
        let res = tensor(&buf);
        assert_eq!(
            res,
            Err(ImportError::Wire {
                message: "TensorProto",
                error: WireError::Mismatch(14, 0),
            })
        );
    }
}
