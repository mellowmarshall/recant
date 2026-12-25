//! The configuration format: one 32-bit word per operation, in PISA-T's
//! field layout (`spec/isa/README.md`, [R-ENC]), and the configuration
//! image the controller streams into the array.
//!
//! Operation word: opcode in bits 26–31, F1 in 21–25, F2 in 16–20, F3 in
//! 11–15, a shift in 6–10. The PISA-T operations keep their opcodes and
//! fields, so their words are PISA-T words. `NOP` is the all-zero word
//! (PISA-T's `HALT`; the engine has no `HALT`: the sequencer ends the
//! run). The engine operations use opcodes 40–45 (illegal in PISA-T v0.1); a move puts its register
//! in F1 and its direction in F2. A word decodes only if it is canonical.
//!
//! Image: [`MAGIC`] (format 1, implicit outer repeat 1) or [`MAGIC_V2`]
//! (format 2, carrying [`Config::repeat`] > 1 right after the shape),
//! `rows | cols << 8`, optional `repeat` (format 2 only), the segment
//! count, then per segment its repeat count, its slot count and
//! `slots × PEs` operation words (slot-major, PEs row-major); then the
//! live-register count and (`pe << 8 | reg`, value) pairs; the constant
//! count and pairs; the token count and (`pe << 8 | dir`, value) pairs.

use crate::config::{Config, ConfigError, Segment, Topology};
use crate::op::{Dir, Op, Reg};

/// First word of a format-1 image ("EN", format 1; outer repeat is 1).
pub const MAGIC: u32 = 0x454E_0001;

/// First word of a format-2 image ("EN", format 2; carries `Config::repeat`).
pub const MAGIC_V2: u32 = 0x454E_0002;

fn field(w: u32, lo: u32) -> u8 {
    ((w >> lo) & 31) as u8
}

/// The operation word of `op`.
pub fn encode(op: Op) -> u32 {
    let w = |opc: u32, f1: Reg, f2: u32, f3: u32, sh: u8| {
        opc << 26 | (f1.index() as u32) << 21 | f2 << 16 | f3 << 11 | u32::from(sh) << 6
    };
    let r = |x: Reg| x.index() as u32;
    match op {
        Op::Nop => 0,
        Op::Add { d, s } => w(1, d, r(s), 0, 0),
        Op::Sub { d, s } => w(2, d, r(s), 0, 0),
        Op::Xor { d, s } => w(3, d, r(s), 0, 0),
        Op::Neg { d } => w(4, d, 0, 0, 0),
        Op::Andx { d, a, b } => w(7, d, r(a), r(b), 0),
        Op::Orx { d, a, b } => w(8, d, r(a), r(b), 0),
        Op::Mac { d, a, b } => w(9, d, r(a), r(b), 0),
        Op::Sllx { d, a, sh } => w(10, d, r(a), 0, sh),
        Op::Srlx { d, a, sh } => w(11, d, r(a), 0, sh),
        Op::Swap { a, b } => w(12, a, r(b), 0, 0),
        Op::Cswap { c, a, b } => w(13, c, r(a), r(b), 0),
        Op::Rotl { d, sh } => w(30, d, 0, 0, sh),
        Op::Rotr { d, sh } => w(31, d, 0, 0, sh),
        Op::Sltux { d, a, b } => w(32, d, r(a), r(b), 0),
        Op::Mulhx { d, a, b } => w(40, d, r(a), r(b), 0),
        Op::Msub { d, a, b } => w(41, d, r(a), r(b), 0),
        Op::Send { dir, s } => w(42, s, dir.bits(), 0, 0),
        Op::Recv { d, dir } => w(43, d, dir.bits(), 0, 0),
        Op::Unsend { dir, s } => w(44, s, dir.bits(), 0, 0),
        Op::Unrecv { d, dir } => w(45, d, dir.bits(), 0, 0),
    }
}

/// The operation of a canonical word, or `None`.
pub fn decode(w: u32) -> Option<Op> {
    let r = |lo| Reg::new(field(w, lo)).expect("5-bit field");
    let (d, a, b, sh) = (r(21), r(16), r(11), field(w, 6));
    let dir = Dir::ALL.get(usize::from(field(w, 16)));
    let op = match w >> 26 {
        0 => Op::Nop,
        1 => Op::Add { d, s: a },
        2 => Op::Sub { d, s: a },
        3 => Op::Xor { d, s: a },
        4 => Op::Neg { d },
        7 => Op::Andx { d, a, b },
        8 => Op::Orx { d, a, b },
        9 => Op::Mac { d, a, b },
        10 => Op::Sllx { d, a, sh },
        11 => Op::Srlx { d, a, sh },
        12 => Op::Swap { a: d, b: a },
        13 => Op::Cswap { c: d, a, b },
        30 => Op::Rotl { d, sh },
        31 => Op::Rotr { d, sh },
        32 => Op::Sltux { d, a, b },
        40 => Op::Mulhx { d, a, b },
        41 => Op::Msub { d, a, b },
        42 => Op::Send { dir: *dir?, s: d },
        43 => Op::Recv { d, dir: *dir? },
        44 => Op::Unsend { dir: *dir?, s: d },
        45 => Op::Unrecv { d, dir: *dir? },
        _ => return None,
    };
    (encode(op) == w).then_some(op)
}

/// Word count of [`to_image`]`(cfg)` without allocating the image.
pub(crate) fn image_len(cfg: &Config) -> u64 {
    let header = if cfg.repeat == 1 { 2u64 } else { 3u64 };
    let segments: u64 = cfg
        .segments
        .iter()
        .map(|s| 2 + s.slots.iter().map(|slot| slot.len() as u64).sum::<u64>())
        .sum();
    let lists = 3 + 2 * (cfg.live.len() + cfg.consts.len() + cfg.tokens.len()) as u64;
    header + 1 + segments + lists
}

/// The image of `cfg` (format 1 when `cfg.repeat == 1`, format 2 otherwise).
pub fn to_image(cfg: &Config) -> Vec<u32> {
    let shape = (cfg.topo.rows | cfg.topo.cols << 8) as u32;
    let mut out = Vec::with_capacity(image_len(cfg) as usize);
    if cfg.repeat == 1 {
        out.extend([MAGIC, shape]);
    } else {
        out.extend([MAGIC_V2, shape, cfg.repeat]);
    }
    out.push(cfg.segments.len() as u32);
    for s in &cfg.segments {
        out.extend([s.repeat, s.slots.len() as u32]);
        out.extend(s.slots.iter().flatten().map(|&op| encode(op)));
    }
    for list in [&cfg.live, &cfg.consts] {
        out.push(list.len() as u32);
        for &(pe, r, v) in list {
            out.extend([(pe << 8 | r.index()) as u32, v]);
        }
    }
    out.push(cfg.tokens.len() as u32);
    for &(pe, d, v) in &cfg.tokens {
        out.extend([(pe as u32) << 8 | d.bits(), v]);
    }
    out
}

fn next_word(rest: &mut &[u32]) -> Result<u32, ConfigError> {
    let slice = *rest;
    let Some((&w, tail)) = slice.split_first() else {
        return Err(ConfigError("image: truncated".into()));
    };
    *rest = tail;
    Ok(w)
}

/// The configuration of an image, checked ([`Config::check`]).
pub fn from_image(words: &[u32]) -> Result<Config, ConfigError> {
    let bad = |m: &str| ConfigError(format!("image: {m}"));
    let mut rest = words;
    let magic = next_word(&mut rest)?;
    if magic != MAGIC && magic != MAGIC_V2 {
        return Err(bad("bad magic"));
    }
    let shape = next_word(&mut rest)?;
    let topo = Topology {
        rows: (shape & 0xff) as usize,
        cols: (shape >> 8 & 0xff) as usize,
    };
    if shape >> 16 != 0 {
        return Err(bad("bad shape word"));
    }
    if topo.rows == 0 || topo.cols == 0 {
        return Err(bad("empty array"));
    }
    let mut cfg = Config::new(topo);
    if magic == MAGIC_V2 {
        cfg.repeat = next_word(&mut rest)?;
        if cfg.repeat == 1 {
            return Err(bad("non-canonical repeat"));
        }
    }
    let segs = next_word(&mut rest)? as usize;
    if segs > rest.len() / 2 {
        return Err(bad("truncated"));
    }
    let pes = topo.pes();
    for _ in 0..segs {
        let repeat = next_word(&mut rest)?;
        let len = next_word(&mut rest)? as usize;
        if len > rest.len() / pes {
            return Err(bad("truncated"));
        }
        let mut slots = Vec::with_capacity(len.min(1 << 16));
        for _ in 0..len {
            let mut slot = Vec::with_capacity(pes);
            for _ in 0..pes {
                let w = next_word(&mut rest)?;
                slot.push(decode(w).ok_or_else(|| bad("bad operation word"))?);
            }
            slots.push(slot);
        }
        cfg.segments.push(Segment { repeat, slots });
    }
    for consts in [false, true] {
        let count = next_word(&mut rest)? as usize;
        if count > rest.len() / 2 {
            return Err(bad("truncated"));
        }
        for _ in 0..count {
            let (site, v) = (next_word(&mut rest)?, next_word(&mut rest)?);
            let r = Reg::new((site & 0xff) as u8).ok_or_else(|| bad("bad register"))?;
            let entry = ((site >> 8) as usize, r, v);
            if consts {
                cfg.consts.push(entry)
            } else {
                cfg.live.push(entry)
            }
        }
    }
    let tokens = next_word(&mut rest)? as usize;
    if tokens > rest.len() / 2 {
        return Err(bad("truncated"));
    }
    for _ in 0..tokens {
        let (site, v) = (next_word(&mut rest)?, next_word(&mut rest)?);
        let d = *Dir::ALL
            .get((site & 0xff) as usize)
            .ok_or_else(|| bad("bad direction"))?;
        cfg.tokens.push(((site >> 8) as usize, d, v));
    }
    if !rest.is_empty() {
        return Err(bad("trailing words"));
    }
    cfg.check()?;
    Ok(cfg)
}

#[cfg(test)]
mod tests {
    use super::{MAGIC, from_image, image_len, to_image};
    use crate::config::{Config, SegmentBuilder, Topology};
    use crate::op::{Dir, Op, Reg};

    #[test]
    fn image_len_matches_to_image_len() {
        let topo = Topology::DEFAULT;
        let empty = Config::new(topo);
        assert_eq!(image_len(&empty), to_image(&empty).len() as u64);

        let (r1, r2, r3) = (Reg::r(1), Reg::r(2), Reg::r(3));
        let mut seg = SegmentBuilder::new(topo.pes());
        seg.place(0, 0, Op::Neg { d: r1 });
        seg.place(1, 2, Op::Xor { d: r2, s: r1 });
        let mut cfg = Config::new(topo);
        cfg.segments.push(seg.clone().finish(3));
        cfg.live.push((0, r1, 7));
        cfg.consts.push((1, r3, 9));
        cfg.tokens.push((0, Dir::E, 11));
        assert_eq!(image_len(&cfg), to_image(&cfg).len() as u64);

        cfg.repeat = 4;
        cfg.segments.push(seg.finish(2));
        assert_eq!(image_len(&cfg), to_image(&cfg).len() as u64);
    }

    #[test]
    fn from_image_rejects_zero_dim_and_oversized_counts() {
        let zero_dim = [MAGIC, 0, 1, 1, u32::MAX];
        assert!(from_image(&zero_dim).is_err());

        let zero_rows = [MAGIC, 4 << 8, 1, 1, u32::MAX];
        assert!(from_image(&zero_rows).is_err());

        let zero_cols = [MAGIC, 4, 1, 1, u32::MAX];
        assert!(from_image(&zero_cols).is_err());

        let huge_slots = [MAGIC, 1 | (1 << 8), 1, 1, u32::MAX];
        assert!(from_image(&huge_slots).is_err());

        let huge_segs = [MAGIC, 1 | (1 << 8), u32::MAX];
        assert!(from_image(&huge_segs).is_err());
    }
}
