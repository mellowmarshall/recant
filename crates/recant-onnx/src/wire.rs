//! A bounded protobuf wire reader (the encoding of
//! <https://protobuf.dev/programming-guides/encoding/>), for the ONNX
//! messages [`crate::proto`] decodes.
//!
//! It reads one message level at a time: [`Reader`] gives the fields of one
//! message, each a field number and a [`Value`], and a length-delimited
//! value is a borrowed slice of the input that the caller reads with a new
//! [`Reader`] when its schema says it is a message. The reader itself never
//! recurses, never allocates, and never panics: every length is checked
//! against the bytes left before it is used, a varint is at most 10 bytes,
//! and the input is at most [`MAX_BYTES`]. Wire types 0 (varint), 1
//! (64-bit), 2 (length-delimited) and 5 (32-bit) are read; the deprecated
//! groups (3, 4), the reserved types (6, 7) and field number 0 are errors.

/// The largest input the importer reads: 64 MiB.
pub const MAX_BYTES: usize = 64 << 20;

/// Why a byte string is not a well-formed protobuf message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WireError {
    /// The input is longer than [`MAX_BYTES`].
    TooLarge(usize),
    /// A tag or value runs past the end of its message.
    Truncated(usize),
    /// A varint has more than 10 bytes, or a 10th byte above 1.
    LongVarint(usize),
    /// A wire type this reader does not read (groups, reserved).
    WireType(u8, usize),
    /// Field number 0, or one above 2^29 - 1.
    FieldNumber(u64, usize),
    /// A length-delimited value longer than the bytes left.
    Length(u64, usize),
    /// A field has a wire type its schema does not allow.
    Mismatch(u32, usize),
    /// A repeated field holds more values than its cap.
    TooMany(usize, usize),
}

impl std::fmt::Display for WireError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            WireError::TooLarge(n) => write!(f, "{n} bytes is past the {MAX_BYTES}-byte limit"),
            WireError::Truncated(at) => write!(f, "truncated at byte {at}"),
            WireError::LongVarint(at) => write!(f, "varint longer than 10 bytes at byte {at}"),
            WireError::WireType(t, at) => write!(f, "wire type {t} at byte {at} is not read"),
            WireError::FieldNumber(n, at) => write!(f, "field number {n} at byte {at}"),
            WireError::Length(n, at) => write!(f, "length {n} at byte {at} runs past the end"),
            WireError::Mismatch(n, at) => {
                write!(f, "field {n} at byte {at} has the wrong wire type")
            }
            WireError::TooMany(cap, at) => write!(f, "more than {cap} values at byte {at}"),
        }
    }
}

/// One field's value, by wire type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Value<'a> {
    /// Wire type 0.
    Varint(u64),
    /// Wire type 1.
    Fixed64(u64),
    /// Wire type 2: a string, bytes, a message or a packed repeated field.
    Bytes(&'a [u8]),
    /// Wire type 5.
    Fixed32(u32),
}

/// One field of a message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Field<'a> {
    /// The field number.
    pub number: u32,
    /// The value.
    pub value: Value<'a>,
    /// The byte offset of its tag in the slice the reader reads.
    pub at: usize,
}

impl<'a> Field<'a> {
    /// The value as a varint, or [`WireError::Mismatch`].
    pub fn varint(&self) -> Result<u64, WireError> {
        match self.value {
            Value::Varint(v) => Ok(v),
            _ => Err(WireError::Mismatch(self.number, self.at)),
        }
    }

    /// The value as length-delimited bytes, or [`WireError::Mismatch`].
    pub fn bytes(&self) -> Result<&'a [u8], WireError> {
        match self.value {
            Value::Bytes(b) => Ok(b),
            _ => Err(WireError::Mismatch(self.number, self.at)),
        }
    }

    /// The value as a 32-bit word, or [`WireError::Mismatch`].
    pub fn fixed32(&self) -> Result<u32, WireError> {
        match self.value {
            Value::Fixed32(v) => Ok(v),
            _ => Err(WireError::Mismatch(self.number, self.at)),
        }
    }
}

/// The fields of one message, in order. After an error it gives no more.
#[derive(Clone, Debug)]
pub struct Reader<'a> {
    buf: &'a [u8],
    pos: usize,
    failed: bool,
}

impl<'a> Reader<'a> {
    /// A reader of the message `buf`; [`WireError::TooLarge`] past
    /// [`MAX_BYTES`].
    pub fn new(buf: &'a [u8]) -> Result<Reader<'a>, WireError> {
        if buf.len() > MAX_BYTES {
            return Err(WireError::TooLarge(buf.len()));
        }
        Ok(Reader {
            buf,
            pos: 0,
            failed: false,
        })
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], WireError> {
        let end = self.pos.checked_add(n).filter(|e| *e <= self.buf.len());
        let end = end.ok_or(WireError::Truncated(self.pos))?;
        let out = &self.buf[self.pos..end];
        self.pos = end;
        Ok(out)
    }

    fn field(&mut self) -> Result<Field<'a>, WireError> {
        let at = self.pos;
        let tag = varint(self.buf, &mut self.pos)?;
        let number = tag >> 3;
        if number == 0 || number > (1 << 29) - 1 {
            return Err(WireError::FieldNumber(number, at));
        }
        let value = match tag & 7 {
            0 => Value::Varint(varint(self.buf, &mut self.pos)?),
            1 => Value::Fixed64(u64::from_le_bytes(
                self.take(8)?.try_into().unwrap_or([0; 8]),
            )),
            2 => {
                let len_at = self.pos;
                let len = varint(self.buf, &mut self.pos)?;
                let left = (self.buf.len() - self.pos) as u64;
                if len > left {
                    return Err(WireError::Length(len, len_at));
                }
                Value::Bytes(self.take(len as usize)?)
            }
            5 => Value::Fixed32(u32::from_le_bytes(
                self.take(4)?.try_into().unwrap_or([0; 4]),
            )),
            t => return Err(WireError::WireType(t as u8, at)),
        };
        Ok(Field {
            number: number as u32,
            value,
            at,
        })
    }
}

impl<'a> Iterator for Reader<'a> {
    type Item = Result<Field<'a>, WireError>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.failed || self.pos >= self.buf.len() {
            return None;
        }
        let f = self.field();
        self.failed = f.is_err();
        Some(f)
    }
}

/// The varint at `*pos` of `buf`, moving `*pos` past it.
fn varint(buf: &[u8], pos: &mut usize) -> Result<u64, WireError> {
    let start = *pos;
    let mut v = 0u64;
    for k in 0..10 {
        let b = *buf.get(*pos).ok_or(WireError::Truncated(*pos))?;
        *pos += 1;
        if k == 9 && b > 1 {
            return Err(WireError::LongVarint(start));
        }
        v |= u64::from(b & 0x7f) << (7 * k);
        if b & 0x80 == 0 {
            return Ok(v);
        }
    }
    Err(WireError::LongVarint(start))
}

/// Push `v` to `out` unless `out` already holds `cap` values.
fn push<T>(out: &mut Vec<T>, v: T, cap: usize, at: usize) -> Result<(), WireError> {
    if out.len() >= cap {
        return Err(WireError::TooMany(cap, at));
    }
    out.push(v);
    Ok(())
}

/// The values of a repeated varint field, packed (wire type 2) or not,
/// appended to `out`, which may hold at most `cap` values.
pub fn varints(f: &Field<'_>, out: &mut Vec<u64>, cap: usize) -> Result<(), WireError> {
    match f.value {
        Value::Varint(v) => push(out, v, cap, f.at)?,
        Value::Bytes(b) => {
            let mut pos = 0;
            while pos < b.len() {
                let v = varint(b, &mut pos)?;
                push(out, v, cap, f.at)?;
            }
        }
        _ => return Err(WireError::Mismatch(f.number, f.at)),
    }
    Ok(())
}

/// The values of a repeated 32-bit field, packed or not, appended to `out`,
/// which may hold at most `cap` values.
pub fn fixed32s(f: &Field<'_>, out: &mut Vec<u32>, cap: usize) -> Result<(), WireError> {
    match f.value {
        Value::Fixed32(v) => push(out, v, cap, f.at)?,
        Value::Bytes(b) if b.len() % 4 == 0 => {
            if out.len() + b.len() / 4 > cap {
                return Err(WireError::TooMany(cap, f.at));
            }
            out.extend(b.as_chunks::<4>().0.iter().map(|c| u32::from_le_bytes(*c)))
        }
        Value::Bytes(_) => return Err(WireError::Truncated(f.at)),
        _ => return Err(WireError::Mismatch(f.number, f.at)),
    }
    Ok(())
}
