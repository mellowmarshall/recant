use crate::{Result, deflate::inflate};

const CRC: [[u32; 256]; 8] = {
    let mut t = [[0; 256]; 8];
    let mut j = 0;
    while j < 256 {
        let mut n = j as u32;
        let mut i = 0;
        while i < 64 {
            n = (n >> 1) ^ (0xedb88320 * (n & 1));
            if i % 8 == 7 {
                t[i / 8][j] = n;
            }
            i += 1;
        }
        j += 1;
    }
    t
};

pub(crate) fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0;
    let (chunks, remainder) = bytes.as_chunks::<8>();
    for chunk in chunks {
        let first = (crc ^ u32::from_le_bytes(chunk[..4].try_into().unwrap())).to_le_bytes();
        crc = CRC[7][first[0] as usize]
            ^ CRC[6][first[1] as usize]
            ^ CRC[5][first[2] as usize]
            ^ CRC[4][first[3] as usize]
            ^ CRC[3][chunk[4] as usize]
            ^ CRC[2][chunk[5] as usize]
            ^ CRC[1][chunk[6] as usize]
            ^ CRC[0][chunk[7] as usize];
    }
    for &byte in remainder {
        crc = CRC[0][(crc as u8 ^ byte) as usize] ^ (crc >> 8);
    }
    !crc
}

fn word(row: &[u8], at: usize) -> usize {
    u16::from_le_bytes(row[at..at + 2].try_into().unwrap()) as usize
}

fn long(row: &[u8], at: usize) -> usize {
    u32::from_le_bytes(row[at..at + 4].try_into().unwrap()) as usize
}

pub(crate) fn members(bytes: &[u8], mut read: impl FnMut(&str, &[u8]) -> Result<()>) -> Result<()> {
    let end = bytes.len().checked_sub(22).ok_or("short ZIP")?;
    let footer = &bytes[end..];
    let count = word(footer, 10);
    let central = long(footer, 16);
    if long(footer, 0) != 0x06054b50
        || long(footer, 4) != 0
        || word(footer, 8) != count
        || word(footer, 20) != 0
        || end.checked_sub(central) != Some(long(footer, 12))
    {
        return Err("invalid ZIP directory".into());
    }
    let mut entries = &bytes[central..end];
    let mut files = &bytes[..central];
    let mut budget = 512 * 1024 * 1024;
    for _ in 0..count {
        let row = entries.get(..46).ok_or("short ZIP directory")?;
        let header = files.get(..30).ok_or("short local header")?;
        let (packed, size) = (long(row, 20), long(row, 24));
        let name_len = word(row, 28);
        let name = entries.get(46..46 + name_len).ok_or("short ZIP name")?;
        let offset = 30 + name_len + word(header, 28);
        if long(row, 0) != 0x02014b50
            || long(header, 0) != 0x04034b50
            || word(row, 8) != 0
            || row[8..18] != header[6..16]
            || long(row, 42) != central - files.len()
            || word(header, 26) != name_len
            || files.get(30..30 + name_len) != Some(name)
            || size > budget
            || size > 128 * 1024 * 1024
        {
            return Err("invalid ZIP member".into());
        }
        let extra = files.get(30 + name_len..offset).ok_or("short ZIP extra")?;
        let sizes_match =
            if long(header, 18) == u32::MAX as usize && long(header, 22) == u32::MAX as usize {
                extra.len() == 20
                    && word(extra, 0) == 1
                    && word(extra, 2) == 16
                    && long(extra, 4) == size
                    && long(extra, 8) == 0
                    && long(extra, 12) == packed
                    && long(extra, 16) == 0
            } else {
                long(header, 18) == packed && long(header, 22) == size
            };
        if !sizes_match {
            return Err("ZIP size mismatch".into());
        }
        budget -= size;
        let data = files
            .get(offset..)
            .and_then(|x| x.get(..packed))
            .ok_or("short ZIP member")?;
        let inflated;
        let payload = match word(row, 10) {
            0 if size == packed => data,
            8 => {
                inflated = inflate(data, size)?;
                &inflated
            }
            _ => return Err("unsupported ZIP method".into()),
        };
        if crc32(payload) != long(row, 16) as u32 {
            return Err("ZIP checksum mismatch".into());
        }
        read(
            std::str::from_utf8(name)?
                .strip_suffix(".npy")
                .ok_or("not an NPY member")?,
            payload,
        )?;
        files = &files[offset + packed..];
        entries = entries
            .get(46 + name_len + word(row, 30) + word(row, 32)..)
            .ok_or("short ZIP record")?;
    }
    if !files.is_empty() || !entries.is_empty() {
        return Err("trailing ZIP data".into());
    }
    Ok(())
}

pub(crate) enum Array {
    Wave(Vec<f64>),
    Text(String),
}

pub(crate) fn array(bytes: &[u8]) -> Result<Array> {
    if bytes.len() < 12 || !bytes.starts_with(b"\x93NUMPY") || bytes[7] != 0 {
        return Err("bad NPY header".into());
    }
    let (start, len) = match bytes[6] {
        1 => (10, word(bytes, 8)),
        2 | 3 => (12, long(bytes, 8)),
        _ => return Err("unsupported NPY version".into()),
    };
    let data = bytes.get(start..).ok_or("short NPY")?;
    let (head, body) = data.split_at_checked(len).ok_or("short NPY header")?;
    let h = std::str::from_utf8(head)?
        .trim()
        .replace([' ', '\'', '"'], "");
    let fields = h
        .strip_prefix("{descr:")
        .and_then(|v| v.strip_suffix(",}"))
        .ok_or("invalid NPY fields")?;
    let (kind, shape) = fields
        .split_once(",fortran_order:False,shape:")
        .ok_or("invalid NPY shape")?;
    if let Some(width) = kind.strip_prefix("<U") {
        if shape != "()" || width.parse::<usize>()?.checked_mul(4) != Some(body.len()) {
            return Err("wrong NPY scalar length".into());
        }
        let text = body
            .as_chunks::<4>()
            .0
            .iter()
            .map(|x| char::from_u32(u32::from_le_bytes(*x)).ok_or("invalid Unicode"))
            .collect::<std::result::Result<String, _>>()?;
        return Ok(Array::Text(text));
    }
    let n = shape
        .strip_prefix('(')
        .and_then(|s| s.strip_suffix(",)"))
        .ok_or("expected vector")?
        .parse::<usize>()?;
    if kind != "<f8" || n.checked_mul(8) != Some(body.len()) {
        return Err("expected little endian f64 vector".into());
    }
    Ok(Array::Wave(
        body.as_chunks::<8>()
            .0
            .iter()
            .map(|x| f64::from_le_bytes(*x))
            .collect(),
    ))
}
