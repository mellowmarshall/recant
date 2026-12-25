//! Value lifetimes and charge states, for the charge checker (#11).
//!
//! Every link passes all live values, so a value lives inside one block:
//! from its definition (the block's head or an instruction) to the one
//! place that consumes it (an instruction or the block's tail). Between the
//! two it is [`Charge::Live`]; after its consumer it is [`Charge::Clean`]:
//! its word moved into the consumer's result and its own wire holds zero.
//! These are the two states of a value's wire. A park flag (park,
//! null-zero, #315) is a property of the word a value holds, carried by
//! the interpreter's store (`interp::Cell`), not a charge state here;
//! `crate::park` checks the flags statically (slice 1 of #11).

use crate::ir::Value;

/// A place in a block.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Pos {
    /// The head link.
    Head,
    /// The i-th instruction.
    Instr(usize),
    /// The tail link.
    Tail,
}

/// Where a value is defined and where it is consumed (its last use).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lifetime {
    /// The block (an index into the procedure's blocks).
    pub block: usize,
    /// The definition.
    pub def: Pos,
    /// The consumer.
    pub last_use: Pos,
}

/// The charge state of a value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Charge {
    /// Defined and not yet consumed: the value holds its word.
    Live,
    /// Consumed: the word moved on and the value is zero.
    Clean,
}

impl Lifetime {
    /// The value's charge state just after `at` in block `block`; `None`
    /// before its definition or in another block, where it does not exist.
    pub fn charge(&self, block: usize, at: Pos) -> Option<Charge> {
        if block != self.block || at < self.def {
            None
        } else if at < self.last_use {
            Some(Charge::Live)
        } else {
            Some(Charge::Clean)
        }
    }
}

/// The lifetimes of the values one block defines, as runs of consecutive
/// values with one definition and one consumer (#2074). A value that a
/// block passes on unchanged lives from its head to its tail, so the runs
/// grow with the block's instructions, not with the store: a map of every
/// value to its [`Lifetime`] took most of a compile's memory.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lifetimes {
    block: usize,
    /// The number of values.
    count: usize,
    /// Each run's first value, length, definition and consumer
    /// (as [`word`]s), by first value; the values as recorded until
    /// [`Lifetimes::sorted`].
    runs: Vec<(u32, u32, u32, u32)>,
}

/// A place in a block as one word: the head 0, the `i`-th instruction
/// `i + 1`, the tail `u32::MAX`.
fn word(at: Pos) -> u32 {
    match at {
        Pos::Head => 0,
        Pos::Instr(i) => u32::try_from(i)
            .ok()
            .filter(|i| *i < u32::MAX - 1)
            .map(|i| i + 1)
            .expect("a block has fewer than 2^32 - 2 instructions"),
        Pos::Tail => u32::MAX,
    }
}

fn pos(w: u32) -> Pos {
    match w {
        0 => Pos::Head,
        u32::MAX => Pos::Tail,
        i => Pos::Instr(i as usize - 1),
    }
}

impl Lifetimes {
    /// The empty table of block `block`.
    pub(crate) fn of(block: usize) -> Self {
        Self {
            block,
            count: 0,
            runs: Vec::new(),
        }
    }

    /// Add `v`, defined at `def` and consumed at `last_use`.
    pub(crate) fn record(&mut self, v: Value, def: Pos, last_use: Pos) {
        self.count += 1;
        self.runs.push((v.0, 1, word(def), word(last_use)));
    }

    pub(crate) fn record_run(&mut self, first: Value, len: usize, def: Pos, last_use: Pos) {
        if len == 0 {
            return;
        }
        self.count += len;
        self.runs.push((
            first.0,
            u32::try_from(len).expect("a run has fewer than 2^32 values"),
            word(def),
            word(last_use),
        ));
    }

    /// The table as runs, once every value is recorded.
    pub(crate) fn sorted(mut self) -> Self {
        if self.runs.len() <= 1 {
            self.runs.shrink_to_fit();
            return self;
        }
        self.runs.sort_unstable_by_key(|r| r.0);
        let mut runs: Vec<(u32, u32, u32, u32)> = Vec::new();
        for r in self.runs {
            match runs.last_mut() {
                Some(l)
                    if l.0.checked_add(l.1) == Some(r.0)
                        && (l.2, l.3) == (r.2, r.3)
                        && l.1.checked_add(r.1).is_some() =>
                {
                    l.1 += r.1;
                }
                _ => runs.push(r),
            }
        }
        runs.shrink_to_fit();
        self.runs = runs;
        self
    }

    /// The number of values.
    pub fn len(&self) -> usize {
        self.count
    }

    /// Does the block define no value?
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// The run that holds `v`.
    fn run(&self, v: &Value) -> Option<&(u32, u32, u32, u32)> {
        let k = self.runs.partition_point(|r| r.0 <= v.0).checked_sub(1)?;
        let r = &self.runs[k];
        (v.0 - r.0 < r.1).then_some(r)
    }

    /// The lifetime of `v`, when the block defines it.
    pub fn get(&self, v: &Value) -> Option<Lifetime> {
        self.run(v).map(|r| self.lifetime(r))
    }

    /// Does the block define `v`?
    pub fn contains_key(&self, v: &Value) -> bool {
        self.run(v).is_some()
    }

    /// The values as runs of consecutive values: each one's first value
    /// and length, in order.
    pub(crate) fn spans(&self) -> impl Iterator<Item = (u32, u32)> + '_ {
        self.runs.iter().map(|r| (r.0, r.1))
    }

    /// The values, in order.
    pub fn keys(&self) -> impl Iterator<Item = Value> + '_ {
        self.runs
            .iter()
            .flat_map(|r| (0..r.1).map(move |k| Value(r.0 + k)))
    }

    /// Each value with its lifetime, in value order.
    pub fn iter(&self) -> impl Iterator<Item = (Value, Lifetime)> + '_ {
        self.runs
            .iter()
            .flat_map(move |r| (0..r.1).map(move |k| (Value(r.0 + k), self.lifetime(r))))
    }

    fn lifetime(&self, r: &(u32, u32, u32, u32)) -> Lifetime {
        Lifetime {
            block: self.block,
            def: pos(r.2),
            last_use: pos(r.3),
        }
    }
}
