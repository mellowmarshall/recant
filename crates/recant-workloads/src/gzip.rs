//! The gzip file format (RFC 1952): members of a 10-byte header, optional
//! fields, a raw DEFLATE stream, CRC-32 and ISIZE.
//!
//! # Reading
//!
//! The input is one or more members back to back and nothing else (RFC 1952
//! §2.2); the output is their data concatenated. Each header must have ID1 =
//! 0x1F, ID2 = 0x8B, CM = 8 and FLG bits 5 to 7 clear. Optional fields come
//! in the RFC order: FEXTRA (XLEN, little-endian, then XLEN bytes), FNAME
//! and FCOMMENT (bytes up to a zero byte), FHCRC (the low 16 bits of the
//! CRC-32 of every header byte before it, checked). The trailer is the
//! CRC-32 of the data and ISIZE, the data length mod 2^32, both
//! little-endian and both checked. CRC-32 is [`crate::crc32`].
//!
//! # Writing
//!
//! [`compress`] writes one member with FLG = 0, MTIME = 0, XFL = 0 and OS =
//! 255 (unknown), and the data from [`crate::deflate::compress`].
//! [`compress_with_header`] writes any [`Header`], including the optional
//! fields.

use alloc::vec;
use alloc::vec::Vec;

use crate::deflate;
use crate::inflate;
use crate::lz77::Params;

/// FLG bit: the data is probably text.
pub const FTEXT: u8 = 1;
/// FLG bit: a header CRC16 follows the optional fields.
pub const FHCRC: u8 = 2;
/// FLG bit: an extra field is present.
pub const FEXTRA: u8 = 4;
/// FLG bit: a zero-terminated file name is present.
pub const FNAME: u8 = 8;
/// FLG bit: a zero-terminated comment is present.
pub const FCOMMENT: u8 = 16;
/// OS byte for an unknown operating system.
pub const OS_UNKNOWN: u8 = 255;

/// A member header.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Header {
    /// FTEXT.
    pub text: bool,
    /// Modification time (seconds since 1970, 0 for none).
    pub mtime: u32,
    /// Extra flags (2 = best compression, 4 = fastest, in gzip's usage).
    pub xfl: u8,
    /// The operating system byte.
    pub os: u8,
    /// The FEXTRA field's bytes.
    pub extra: Option<Vec<u8>>,
    /// The FNAME field, without its terminating zero.
    pub name: Option<Vec<u8>>,
    /// The FCOMMENT field, without its terminating zero.
    pub comment: Option<Vec<u8>>,
    /// Whether FHCRC is present.
    pub header_crc: bool,
}

impl Header {
    /// The header [`compress`] writes.
    pub const MINIMAL: Self = Self {
        text: false,
        mtime: 0,
        xfl: 0,
        os: OS_UNKNOWN,
        extra: None,
        name: None,
        comment: None,
        header_crc: false,
    };
}

/// One decoded member.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    /// Its header.
    pub header: Header,
    /// Its decompressed data.
    pub data: Vec<u8>,
}

/// Why an input is not a valid gzip file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The input ended inside a member (or holds no member).
    Truncated,
    /// ID1, ID2 are not 0x1F, 0x8B.
    BadMagic,
    /// CM is not 8.
    BadMethod(u8),
    /// A reserved FLG bit (5, 6 or 7) is set.
    ReservedFlags(u8),
    /// The FHCRC field does not match the header.
    HeaderCrcMismatch {
        /// The CRC16 in the header.
        stored: u16,
        /// The CRC16 of the header bytes.
        computed: u16,
    },
    /// The DEFLATE data is invalid.
    Deflate(inflate::Error),
    /// The trailer CRC-32 does not match the data.
    CrcMismatch {
        /// The trailer value.
        stored: u32,
        /// The CRC-32 of the data.
        computed: u32,
    },
    /// ISIZE does not match the data length mod 2^32.
    SizeMismatch {
        /// The trailer value.
        stored: u32,
        /// The data length mod 2^32.
        computed: u32,
    },
}

/// A cursor over the input.
struct Cursor<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], Error> {
        let s = self
            .data
            .get(self.pos..self.pos + n)
            .ok_or(Error::Truncated)?;
        self.pos += n;
        Ok(s)
    }

    fn u8(&mut self) -> Result<u8, Error> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u16, Error> {
        Ok(u16::from_le_bytes(
            self.take(2)?.try_into().expect("2 bytes"),
        ))
    }

    fn u32(&mut self) -> Result<u32, Error> {
        Ok(u32::from_le_bytes(
            self.take(4)?.try_into().expect("4 bytes"),
        ))
    }

    /// Bytes up to a zero byte, which is consumed but not returned.
    fn zstring(&mut self) -> Result<Vec<u8>, Error> {
        let rest = &self.data[self.pos..];
        let n = rest.iter().position(|&b| b == 0).ok_or(Error::Truncated)?;
        self.pos += n + 1;
        Ok(rest[..n].to_vec())
    }
}

/// Read one member at the cursor.
fn member(c: &mut Cursor) -> Result<Member, Error> {
    let start = c.pos;
    if c.take(2)? != [0x1F, 0x8B] {
        return Err(Error::BadMagic);
    }
    let cm = c.u8()?;
    if cm != 8 {
        return Err(Error::BadMethod(cm));
    }
    let flg = c.u8()?;
    if flg & 0xE0 != 0 {
        return Err(Error::ReservedFlags(flg));
    }
    let mtime = c.u32()?;
    let xfl = c.u8()?;
    let os = c.u8()?;
    let extra = if flg & FEXTRA != 0 {
        let xlen = c.u16()?;
        Some(c.take(usize::from(xlen))?.to_vec())
    } else {
        None
    };
    let name = (flg & FNAME != 0).then(|| c.zstring()).transpose()?;
    let comment = (flg & FCOMMENT != 0).then(|| c.zstring()).transpose()?;
    if flg & FHCRC != 0 {
        let computed = crate::crc32::checksum(&c.data[start..c.pos]) as u16;
        let stored = c.u16()?;
        if stored != computed {
            return Err(Error::HeaderCrcMismatch { stored, computed });
        }
    }
    let r = inflate::inflate(&c.data[c.pos..]).map_err(Error::Deflate)?;
    c.pos += r.consumed;
    let stored = c.u32()?;
    let computed = crate::crc32::checksum(&r.data);
    if stored != computed {
        return Err(Error::CrcMismatch { stored, computed });
    }
    let stored = c.u32()?;
    let computed = r.data.len() as u32;
    if stored != computed {
        return Err(Error::SizeMismatch { stored, computed });
    }
    let header = Header {
        text: flg & FTEXT != 0,
        mtime,
        xfl,
        os,
        extra,
        name,
        comment,
        header_crc: flg & FHCRC != 0,
    };
    Ok(Member {
        header,
        data: r.data,
    })
}

/// Every member of a gzip file, in order (module docs).
pub fn members(data: &[u8]) -> Result<Vec<Member>, Error> {
    let mut c = Cursor { data, pos: 0 };
    let mut out = vec![member(&mut c)?];
    while c.pos < data.len() {
        out.push(member(&mut c)?);
    }
    Ok(out)
}

/// The data of a gzip file: its members' data concatenated.
pub fn decompress(data: &[u8]) -> Result<Vec<u8>, Error> {
    Ok(members(data)?.into_iter().flat_map(|m| m.data).collect())
}

/// One member with `header` and `data` compressed with `params`. Panics if
/// the FEXTRA field is over 65535 bytes or FNAME or FCOMMENT holds a zero
/// byte (none of these can be written).
pub fn compress_with_header(data: &[u8], header: &Header, params: Params) -> Vec<u8> {
    let flags = [
        (header.text, FTEXT),
        (header.header_crc, FHCRC),
        (header.extra.is_some(), FEXTRA),
        (header.name.is_some(), FNAME),
        (header.comment.is_some(), FCOMMENT),
    ];
    let flg = flags
        .iter()
        .filter(|(on, _)| *on)
        .fold(0, |f, (_, bit)| f | bit);
    let mut out = vec![0x1F, 0x8B, 8, flg];
    out.extend_from_slice(&header.mtime.to_le_bytes());
    out.extend_from_slice(&[header.xfl, header.os]);
    if let Some(extra) = &header.extra {
        let xlen = u16::try_from(extra.len()).expect("FEXTRA holds at most 65535 bytes");
        out.extend_from_slice(&xlen.to_le_bytes());
        out.extend_from_slice(extra);
    }
    for field in [&header.name, &header.comment].into_iter().flatten() {
        assert!(
            !field.contains(&0),
            "FNAME and FCOMMENT cannot hold a zero byte"
        );
        out.extend_from_slice(field);
        out.push(0);
    }
    if header.header_crc {
        let crc16 = crate::crc32::checksum(&out) as u16;
        out.extend_from_slice(&crc16.to_le_bytes());
    }
    out.extend_from_slice(&deflate::compress(data, params));
    out.extend_from_slice(&crate::crc32::checksum(data).to_le_bytes());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out
}

/// One member with [`Header::MINIMAL`] and [`Params::DEFAULT`].
pub fn compress(data: &[u8]) -> Vec<u8> {
    compress_with_header(data, &Header::MINIMAL, Params::DEFAULT)
}
