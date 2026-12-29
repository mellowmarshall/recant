use crate::Result;

struct Bits<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl Bits<'_> {
    fn peek(&self) -> usize {
        let offset = self.pos / 8;
        let mut word = [0; 4];
        if let Some(bytes) = self.bytes.get(offset..offset + 4) {
            word.copy_from_slice(bytes);
        } else if let Some(rest) = self.bytes.get(offset..) {
            word[..rest.len()].copy_from_slice(rest);
        }
        (u32::from_le_bytes(word) >> (self.pos % 8)) as usize
    }

    fn take(&mut self, width: usize) -> Result<usize> {
        let value = self.peek() & ((1 << width) - 1);
        self.pos += width;
        if self.pos > self.bytes.len() * 8 {
            return Err("truncated DEFLATE bits".into());
        }
        Ok(value)
    }
}

struct Codes {
    lookup: Vec<u16>,
    mask: usize,
}

impl Codes {
    fn build(lens: &[usize], allow_single: bool) -> Result<Self> {
        let mut counts = [0usize; 16];
        let max = lens.iter().copied().max().unwrap_or(0);
        for &n in lens {
            if n > 0 {
                counts[n] += 1;
            }
        }
        let mut next = [0; 16];
        for n in 1..=max {
            next[n] = (next[n - 1] + counts[n - 1]) * 2;
        }
        let size = 1 << max;
        if next[max] + counts[max] != size && !(allow_single && max <= 1 && counts[max] <= 1) {
            return Err("invalid Huffman tree".into());
        }
        let mut lookup = vec![0; size];
        for (symbol, &n) in lens.iter().enumerate() {
            if n == 0 {
                continue;
            }
            let index = next[n].reverse_bits() >> (usize::BITS as usize - n);
            next[n] += 1;
            for i in (index..size).step_by(1 << n) {
                lookup[i] = (symbol * 16 + n) as u16;
            }
        }
        Ok(Self {
            lookup,
            mask: size - 1,
        })
    }

    fn read(&self, bits: &mut Bits) -> Result<usize> {
        let code = self.lookup[bits.peek() & self.mask] as usize;
        bits.pos += code & 15;
        if code == 0 || bits.pos > bits.bytes.len() * 8 {
            return Err("invalid or truncated DEFLATE code".into());
        }
        Ok(code >> 4)
    }
}

fn dynamic(bits: &mut Bits) -> Result<(Codes, Codes)> {
    let literals = bits.take(5)? + 257;
    let distances = bits.take(5)? + 1;
    let count = bits.take(4)? + 4;
    if literals > 286 || distances > 30 {
        return Err("invalid DEFLATE tree counts".into());
    }
    let order = [
        16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
    ];
    let mut lengths = [0; 19];
    for i in &order[..count] {
        lengths[*i] = bits.take(3)?;
    }
    let codes = Codes::build(&lengths, false)?;
    let mut lens = Vec::with_capacity(literals + distances);
    while lens.len() < literals + distances {
        let (value, count) = match codes.read(bits)? {
            16 => (*lens.last().ok_or("no code to repeat")?, 3 + bits.take(2)?),
            17 => (0, 3 + bits.take(3)?),
            18 => (0, 11 + bits.take(7)?),
            n => (n, 1),
        };
        lens.resize(lens.len() + count, value);
    }
    if lens.len() != literals + distances || lens[256] == 0 {
        return Err("invalid DEFLATE code lengths".into());
    }
    Ok((
        Codes::build(&lens[..literals], true)?,
        Codes::build(&lens[literals..], true)?,
    ))
}

fn fixed() -> Result<(Codes, Codes)> {
    let mut lengths = [8; 288];
    lengths[144..256].fill(9);
    lengths[256..280].fill(7);
    Ok((
        Codes::build(&lengths, false)?,
        Codes::build(&[5; 32], false)?,
    ))
}

fn block(
    bits: &mut Bits,
    out: &mut Vec<u8>,
    limit: usize,
    (lit, dist): (Codes, Codes),
) -> Result<()> {
    loop {
        let sym = lit.read(bits)?;
        let len = match sym {
            0..256 => {
                if out.len() == limit {
                    return Err("oversize literal".into());
                }
                out.push(sym as u8);
                continue;
            }
            256 => return Ok(()),
            257..=264 => sym - 254,
            265..=284 => {
                let extra = (sym - 261) / 4;
                3 + ((4 + (sym - 265) % 4) << extra) + bits.take(extra)?
            }
            285 => 258,
            _ => return Err("invalid DEFLATE length".into()),
        };
        let n = dist.read(bits)?;
        let back = match n {
            0..=3 => n + 1,
            4..=29 => {
                let extra = n / 2 - 1;
                1 + ((2 + n % 2) << extra) + bits.take(extra)?
            }
            _ => return Err("invalid DEFLATE distance".into()),
        };
        if back > out.len() || len > limit - out.len() {
            return Err("invalid back reference".into());
        }
        let start = out.len() - back;
        if len <= back {
            out.extend_from_within(start..start + len);
        } else {
            for i in start..start + len {
                out.push(out[i]);
            }
        }
    }
}

pub(crate) fn inflate(bytes: &[u8], size: usize) -> Result<Vec<u8>> {
    let mut bits = Bits { bytes, pos: 0 };
    let mut out = Vec::with_capacity(size);
    loop {
        let last = bits.take(1)?;
        match bits.take(2)? {
            0 => {
                bits.pos = bits.pos.next_multiple_of(8);
                let len = bits.take(16)?;
                if len ^ bits.take(16)? != 65535 || len > size - out.len() {
                    return Err("invalid stored block".into());
                }
                let start = bits.pos / 8;
                out.extend_from_slice(bytes.get(start..start + len).ok_or("short block")?);
                bits.pos += len * 8;
            }
            1 => block(&mut bits, &mut out, size, fixed()?)?,
            2 => {
                let codes = dynamic(&mut bits)?;
                block(&mut bits, &mut out, size, codes)?;
            }
            _ => return Err("reserved DEFLATE block".into()),
        }
        if last != 0 {
            break;
        }
    }
    if out.len() != size || bits.pos.div_ceil(8) != bytes.len() {
        return Err("DEFLATE size mismatch".into());
    }
    Ok(out)
}
