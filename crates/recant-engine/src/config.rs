//! The array topology and the static configuration: per-PE operation
//! slots grouped into repeated segments (and an optional outer repeat
//! over the whole segment sequence), the initial register values and
//! the initial link tokens (spec/engine/README.md, "Static configuration").

use crate::op::{Dir, NREGS, Op, Reg};

/// A 2-D mesh of `rows × cols` PEs, row-major. Every PE has a link to each
/// neighbour; a direction off the array leads to an edge port.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Topology {
    /// Rows.
    pub rows: usize,
    /// Columns.
    pub cols: usize,
}

impl Topology {
    /// The slice-1 array: 4 × 4 PEs.
    pub const DEFAULT: Topology = Topology { rows: 4, cols: 4 };

    /// Number of PEs.
    pub fn pes(&self) -> usize {
        self.rows * self.cols
    }

    /// PE index of row `r`, column `c`.
    pub fn pe(&self, r: usize, c: usize) -> usize {
        assert!(r < self.rows && c < self.cols, "PE out of range");
        r * self.cols + c
    }

    /// (row, column) of PE `pe`; panics if `self.cols == 0`.
    pub fn pos(&self, pe: usize) -> (usize, usize) {
        assert!(self.cols > 0, "topology has zero columns");
        (pe / self.cols, pe % self.cols)
    }

    /// The neighbour of `pe` toward `dir`, if it is on the array.
    pub fn neighbour(&self, pe: usize, dir: Dir) -> Option<usize> {
        if self.rows == 0 || self.cols == 0 {
            return None;
        }
        let (r, c) = self.pos(pe);
        if r >= self.rows {
            return None;
        }
        let (r, c) = match dir {
            Dir::N => (r.checked_sub(1)?, c),
            Dir::S => (r + 1, c),
            Dir::W => (r, c.checked_sub(1)?),
            Dir::E => (r, c + 1),
        };
        (r < self.rows && c < self.cols).then(|| self.pe(r, c))
    }

    /// Number of edge ports: one per edge PE side, 2·(rows + cols).
    pub fn ports(&self) -> usize {
        2 * (self.rows + self.cols)
    }

    /// The edge port `pe` reaches toward `dir`, if `dir` leads off the
    /// array. Numbering: north ports by column, then east by row, south by
    /// column, west by row.
    pub fn port(&self, pe: usize, dir: Dir) -> Option<usize> {
        if self.rows == 0 || self.cols == 0 {
            return None;
        }
        let (r, c) = self.pos(pe);
        if r >= self.rows {
            return None;
        }
        match dir {
            Dir::N if r == 0 => Some(c),
            Dir::E if c + 1 == self.cols => Some(self.cols + r),
            Dir::S if r + 1 == self.rows => Some(self.cols + self.rows + c),
            Dir::W if c == 0 => Some(2 * self.cols + self.rows + r),
            _ => None,
        }
    }

    /// The first edge port of `pe` in N, E, S, W order, with its direction.
    pub fn first_port(&self, pe: usize) -> Option<(Dir, usize)> {
        Dir::ALL
            .iter()
            .find_map(|&d| self.port(pe, d).map(|p| (d, p)))
    }
}

/// The park state of a register during a run (PISA-T v0.1 flags).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Park {
    /// Flag 0: clocked; the register is refreshed every cycle.
    Live,
    /// Flag 1, parked at the peak: a configuration constant. It drives its
    /// readers' gates statically and is never written (engine rule; in
    /// PISA-T a parked register is not readable).
    Peak,
    /// Flag 2, NullZero: never named by the PE's slots; holds 0, rails
    /// inactive.
    NullZero,
}

/// A run of slots executed `repeat` times. `slots[i][pe]` is PE `pe`'s
/// operation in slot `i`; all PEs advance in lockstep, one slot per cycle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Segment {
    /// How many times the slots run.
    pub repeat: u32,
    /// The slots, each with one operation per PE.
    pub slots: Vec<Vec<Op>>,
}

/// A static configuration of the array.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    /// The array shape.
    pub topo: Topology,
    /// How many times the whole segment sequence runs (at least 1).
    pub repeat: u32,
    /// The program, in order.
    pub segments: Vec<Segment>,
    /// Initial values of live registers: (PE, register, value).
    pub live: Vec<(usize, Reg, u32)>,
    /// Constants, parked at the peak: (PE, register, value).
    pub consts: Vec<(usize, Reg, u32)>,
    /// Link latches full at the start: (sending PE, direction, value).
    pub tokens: Vec<(usize, Dir, u32)>,
}

/// A configuration the array refuses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfigError(pub String);

impl Config {
    /// An empty configuration for `topo`.
    pub fn new(topo: Topology) -> Config {
        Config {
            topo,
            repeat: 1,
            segments: Vec::new(),
            live: Vec::new(),
            consts: Vec::new(),
            tokens: Vec::new(),
        }
    }

    /// Cycles of one pass through `self.segments`: Σ segment repeat · slots.
    fn pass_cycles(&self) -> u64 {
        self.segments.iter().fold(0u64, |acc, s| {
            acc.saturating_add(u64::from(s.repeat).saturating_mul(s.slots.len() as u64))
        })
    }

    /// Cycles of one full run: `repeat` · Σ segment repeat · slots.
    pub fn cycles(&self) -> u64 {
        u64::from(self.repeat).saturating_mul(self.pass_cycles())
    }

    /// The slot that runs in cycle `cycle` (counted from the start), or
    /// `None` past the end.
    pub fn slot_at(&self, cycle: u64) -> Option<&[Op]> {
        if self.repeat == 0 {
            return None;
        }
        let mut left = if self.repeat == 1 {
            cycle
        } else {
            let pass = self.pass_cycles();
            if pass == 0 || cycle >= u64::from(self.repeat).saturating_mul(pass) {
                return None;
            }
            cycle % pass
        };
        for s in &self.segments {
            let len = s.slots.len() as u64;
            let span = u64::from(s.repeat).saturating_mul(len);
            if left < span {
                return Some(&s.slots[(left % len) as usize]);
            }
            left -= span;
        }
        None
    }

    /// The park state of every register of `pe`.
    pub fn park_flags(&self, pe: usize) -> [Park; NREGS] {
        let mut flags = [Park::NullZero; NREGS];
        for seg in &self.segments {
            for slot in &seg.slots {
                let op = slot[pe];
                if op == Op::Nop {
                    continue;
                }
                for r in op.read_regs().into_iter().flatten() {
                    flags[r.index()] = Park::Live;
                }
            }
        }
        for &(p, r, _) in &self.live {
            if p == pe {
                flags[r.index()] = Park::Live;
            }
        }
        for &(p, r, _) in &self.consts {
            if p == pe {
                flags[r.index()] = Park::Peak;
            }
        }
        flags[0] = Park::NullZero;
        flags
    }

    /// The static checks: shapes, operand rules, no write to a constant,
    /// one initial value per register, tokens on links only.
    pub fn check(&self) -> Result<(), ConfigError> {
        let err = |m: String| Err(ConfigError(m));
        let n = self.topo.pes();
        if n == 0 {
            return err("empty array".into());
        }
        if self.repeat == 0 {
            return err("repeat count is zero".into());
        }
        let mut seen = vec![0u32; n];
        for &(pe, r, _) in self.live.iter().chain(&self.consts) {
            let bit = 1u32 << r.index();
            if pe >= n || r == Reg::ZERO || seen[pe] & bit != 0 {
                return err(format!(
                    "bad or repeated initial value for PE {pe} r{}",
                    r.index()
                ));
            }
            seen[pe] |= bit;
        }
        let mut const_mask = vec![0u32; n];
        for &(pe, r, _) in &self.consts {
            const_mask[pe] |= 1u32 << r.index();
        }
        let mut pass = 0u64;
        for (si, seg) in self.segments.iter().enumerate() {
            if seg.slots.is_empty() || seg.repeat == 0 {
                return err(format!("segment {si} is empty"));
            }
            pass = u64::from(seg.repeat)
                .checked_mul(seg.slots.len() as u64)
                .and_then(|span| pass.checked_add(span))
                .ok_or_else(|| ConfigError("cycle count overflow".into()))?;
            for (i, slot) in seg.slots.iter().enumerate() {
                if slot.len() != n {
                    return err(format!(
                        "segment {si} slot {i}: {} ops for {n} PEs",
                        slot.len()
                    ));
                }
                for (pe, &op) in slot.iter().enumerate() {
                    if op == Op::Nop {
                        continue;
                    }
                    op.check()
                        .map_err(|m| ConfigError(format!("segment {si} slot {i} PE {pe}: {m}")))?;
                    let mask = const_mask[pe];
                    if mask != 0
                        && op
                            .write_regs()
                            .into_iter()
                            .flatten()
                            .any(|r| mask & (1u32 << r.index()) != 0)
                    {
                        return err(format!("segment {si} slot {i} PE {pe}: writes a constant"));
                    }
                }
            }
        }
        if pass.checked_mul(u64::from(self.repeat)).is_none() {
            return err("cycle count overflow".into());
        }
        let mut latches = vec![0u8; n];
        for &(pe, dir, _) in &self.tokens {
            let bit = 1u8 << dir.bits();
            if pe >= n || self.topo.neighbour(pe, dir).is_none() || latches[pe] & bit != 0 {
                return err(format!("bad or repeated token at PE {pe} {dir:?}"));
            }
            latches[pe] |= bit;
        }
        Ok(())
    }
}

/// Builds one segment slot by slot; unplaced slots are `NOP`.
#[derive(Clone, Debug)]
pub struct SegmentBuilder {
    pes: usize,
    slots: Vec<Vec<Op>>,
}

impl SegmentBuilder {
    /// An empty segment for `pes` PEs.
    pub fn new(pes: usize) -> SegmentBuilder {
        SegmentBuilder {
            pes,
            slots: Vec::new(),
        }
    }

    /// Number of slots so far.
    pub fn len(&self) -> usize {
        self.slots.len()
    }

    /// Whether no slot has been placed.
    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    /// Put `op` on `pe` in slot `slot`; panics if the slot is taken.
    pub fn place(&mut self, pe: usize, slot: usize, op: Op) {
        while self.slots.len() <= slot {
            self.slots.push(vec![Op::Nop; self.pes]);
        }
        assert_eq!(
            self.slots[slot][pe],
            Op::Nop,
            "slot {slot} of PE {pe} taken"
        );
        self.slots[slot][pe] = op;
    }

    /// Put `ops` on `pe` from slot `start` on.
    pub fn place_all(&mut self, pe: usize, start: usize, ops: &[Op]) {
        for (i, &op) in ops.iter().enumerate() {
            self.place(pe, start + i, op);
        }
    }

    /// Pad to at least `len` slots.
    pub fn pad_to(&mut self, len: usize) {
        while self.slots.len() < len {
            self.slots.push(vec![Op::Nop; self.pes]);
        }
    }

    /// The segment, run `repeat` times.
    pub fn finish(self, repeat: u32) -> Segment {
        Segment {
            repeat,
            slots: self.slots,
        }
    }
}
