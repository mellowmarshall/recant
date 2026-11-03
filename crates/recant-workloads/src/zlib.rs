//! The zlib format (RFC 1950): a 2-byte header, a raw DEFLATE stream and the
//! Adler-32 of the data, big-endian.
//!
//! # Reading
//!
//! The header checks are zlib's, in its order: (CMF·256 + FLG) must be a
//! multiple of 31 (FCHECK); CM must be 8; CINFO must be at most 7; FDICT must
//! be clear (no preset dictionary is known here). The window is 2^(CINFO +
//! 8) bytes, and a match reaching further back is an error. FLEVEL is not
//! checked. The Adler-32 ([`crate::adler32`]) is checked, and nothing may
//! follow it.
//!
//! # Writing
//!
//! [`compress`] writes CMF = 0x78 (CM = 8, CINFO = 7: the 32 KiB window),
//! FLG = 0x9C (FLEVEL = 2, the default level; FDICT clear; FCHECK = 28),
//! the data from [`crate::deflate::compress`] and the Adler-32.

use alloc::vec;
use alloc::vec::Vec;

use crate::adler32;
use crate::deflate;
use crate::inflate;
use crate::lz77::Params;

/// CMF as written: CM = 8, CINFO = 7.
pub const CMF: u8 = 0x78;
/// FLG as written: FLEVEL = 2, FDICT = 0, FCHECK so that the pair is a
/// multiple of 31.
pub const FLG: u8 = 0x9C;

/// Why an input is not a valid zlib stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The input ended inside the stream.
    Truncated,
    /// (CMF·256 + FLG) is not a multiple of 31.
    BadHeaderCheck,
    /// CM is not 8.
    BadMethod(u8),
    /// CINFO is above 7.
    BadWindow(u8),
    /// FDICT is set.
    PresetDictionary,
    /// The DEFLATE data is invalid.
    Deflate(inflate::Error),
    /// The Adler-32 does not match the data.
    AdlerMismatch {
        /// The trailer value.
        stored: u32,
        /// The Adler-32 of the data.
        computed: u32,
    },
    /// Bytes after the Adler-32.
    TrailingData,
}

/// The data of a zlib stream (module docs).
pub fn decompress(data: &[u8]) -> Result<Vec<u8>, Error> {
    let (cmf, flg) = match data {
        [a, b, ..] => (*a, *b),
        _ => return Err(Error::Truncated),
    };
    if (u16::from(cmf) << 8 | u16::from(flg)) % 31 != 0 {
        return Err(Error::BadHeaderCheck);
    }
    if cmf & 0x0F != 8 {
        return Err(Error::BadMethod(cmf & 0x0F));
    }
    let cinfo = cmf >> 4;
    if cinfo > 7 {
        return Err(Error::BadWindow(cinfo));
    }
    if flg & 0x20 != 0 {
        return Err(Error::PresetDictionary);
    }
    let r = inflate::inflate_window(&data[2..], 1 << (cinfo + 8)).map_err(Error::Deflate)?;
    let at = 2 + r.consumed;
    let trailer = data.get(at..at + 4).ok_or(Error::Truncated)?;
    let stored = u32::from_be_bytes(trailer.try_into().expect("4 bytes"));
    let computed = adler32::checksum(&r.data);
    if stored != computed {
        return Err(Error::AdlerMismatch { stored, computed });
    }
    if data.len() != at + 4 {
        return Err(Error::TrailingData);
    }
    Ok(r.data)
}

/// A zlib stream of `data` compressed with `params` (module docs).
pub fn compress_with(data: &[u8], params: Params) -> Vec<u8> {
    let mut out = vec![CMF, FLG];
    out.extend_from_slice(&deflate::compress(data, params));
    out.extend_from_slice(&adler32::checksum(data).to_be_bytes());
    out
}

/// A zlib stream of `data` with [`Params::DEFAULT`].
pub fn compress(data: &[u8]) -> Vec<u8> {
    compress_with(data, Params::DEFAULT)
}
