//! Linear regions: the maximal runs of a block's instructions that the
//! linear reading takes (`crate::linear`), each with the affine map it is
//! on the words of the store variables it touches (its slots).
//!
//! A value of a block lives in one store variable: the head defines one
//! value per variable in store order, an update's result takes its
//! source's variable, a swap's `dst.0` takes the variable of `src.0` (and
//! holds the word of `src.1`), and a call's results take the variables in
//! store order. A block whose tail does not pass each variable's value in
//! its own place is left alone (the backend refuses such a block too).
//!
//! **Under an entry contract** ([`find_under`], issue #336): the caller
//! may say which bits of each variable's word are 0 when the procedure
//! starts (a lifted program's start store: each input below `2^width`,
//! every other variable 0). In the entry block (a `begin` head), the
//! linear reading takes the one-bit forms (`crate::onebit`), and a slot
//! whose word is still its head value reads those bits as 0, and its map
//! keeps them in place (the identity on them, which is any value of a bit
//! that is 0). The region's map is then its meaning on the starts that
//! meet the contract only, and the rewrite is right on those only: the
//! `rewrite` certificate, which proves a block from every entry, cannot
//! prove it, and the caller must prove the program under the same
//! contract (recant-core-model's `tests/lifted.rs` proves the optimized
//! lifted program with the `lift` certificate, whose start store is the
//! lifter's).

use crate::gf2::{Affine, Bits, Mat, Mat32};
use crate::linear::{self, Form};
use recant_mir::ir::{Block, Instr, Link, Proc, Value};
use std::borrow::Cow;
use std::collections::HashMap;

/// A linear region of a procedure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Region {
    /// The block's index in the procedure.
    pub block: usize,
    /// The first instruction of the region in the block's body.
    pub start: usize,
    /// One past its last instruction.
    pub end: usize,
    /// The store variables it reads or writes, ascending (its slots).
    pub slots: Vec<usize>,
    /// The value each slot holds when the region starts.
    pub inputs: Vec<Value>,
    /// The value each slot holds when it ends.
    pub outputs: Vec<Value>,
    /// The region's meaning on its slots' bits (32 per slot, in slot order).
    pub map: Affine,
    /// The bits of each slot's start word known to be 0 (the entry
    /// contract of [`find_under`]; all 0 without one).
    pub zero: Vec<u32>,
}

impl Region {
    /// The 32 × 32 block of the map from slot `j` to slot `i`.
    pub fn block32(&self, i: usize, j: usize) -> Mat32 {
        block32(&self.map.m, i, j)
    }
}

/// The 32 × 32 block of `m` from slot `j` to slot `i`.
pub fn block32(m: &Mat, i: usize, j: usize) -> Mat32 {
    std::array::from_fn(|r| m.rows[32 * i + r].word(j))
}

/// A region being read: the forms of every variable's word over the
/// block's variables' bits at its start (`None`: the variable's own input
/// word, [`Form::input`], built only when the region reads or writes it;
/// issue #226).
struct Open {
    start: usize,
    forms: Vec<Option<Form>>,
    inputs: Vec<Value>,
    touched: Vec<bool>,
    /// The bits of each variable's start word known to be 0.
    zero: Vec<u32>,
    /// Under an entry contract: the one-bit forms are read
    /// (`crate::linear::expr_under`).
    one_bit: bool,
}

impl Open {
    /// The form of variable `s`'s word, over `n` input bits.
    fn form(&self, s: usize, n: usize) -> Cow<'_, Form> {
        match &self.forms[s] {
            Some(f) => Cow::Borrowed(f),
            None => Cow::Owned(Form::input_under(n, s, self.zero[s])),
        }
    }
}

/// Every linear region of `p`, whose module has `vars` store variables.
pub fn find(p: &Proc, vars: usize) -> Vec<Region> {
    find_under(p, vars, &[])
}

/// Every linear region of `p` when bit `r` of variable `s` is 0 at the
/// procedure's start wherever `zero[s]` has bit `r` (the entry contract,
/// module documentation; `zero` empty: none).
pub fn find_under(p: &Proc, vars: usize, zero: &[u32]) -> Vec<Region> {
    let mut out = Vec::new();
    for (k, b) in p.blocks.iter().enumerate() {
        let entry = matches!(b.head, Link::Ends(_)) && zero.len() == vars;
        let z = if entry { zero } else { &[] };
        if let Some(rs) = in_block(k, b, vars, z) {
            out.extend(rs);
        }
    }
    out
}

/// The regions of block `k`, or `None` when its tail does not pass each
/// variable's value in its place; `zero` is the entry contract of its
/// head values (empty: none).
fn in_block(k: usize, b: &Block, vars: usize, zero: &[u32]) -> Option<Vec<Region>> {
    let n = 32 * vars;
    let mut live: Vec<Value> = b.head.values().to_vec();
    if live.len() != vars {
        return None;
    }
    let head = live.clone();
    let mut slot: HashMap<Value, usize> = live.iter().enumerate().map(|(i, v)| (*v, i)).collect();
    let mut out = Vec::new();
    let mut open: Option<Open> = None;
    for (at, ins) in b.body.iter().enumerate() {
        let mut run = open.take().unwrap_or_else(|| Open {
            start: at,
            forms: vec![None; vars],
            inputs: live.clone(),
            touched: vec![false; vars],
            // a word still its head value keeps the contract's zero bits
            zero: (0..vars)
                .map(|s| match zero.get(s) {
                    Some(z) if live[s] == head[s] => *z,
                    _ => 0,
                })
                .collect(),
            one_bit: !zero.is_empty(),
        });
        if step(&mut run, ins, &slot, n) {
            open = Some(run);
        } else if run.start < at {
            out.push(close(k, run, at, &live));
        }
        // the variables of the values the instruction defines
        match ins {
            Instr::Update { dst, src, .. }
            | Instr::Mem { dst, src, .. }
            | Instr::Flag { dst, src, .. } => {
                let s = slot[src];
                slot.insert(*dst, s);
                live[s] = *dst;
            }
            Instr::Swap { dst, src } => {
                let (a, c) = (slot[&src.0], slot[&src.1]);
                slot.insert(dst.0, a);
                slot.insert(dst.1, c);
                live[a] = dst.0;
                live[c] = dst.1;
            }
            Instr::Call { results, .. } => {
                for (s, v) in results.iter().enumerate() {
                    slot.insert(*v, s);
                    live[s] = *v;
                }
            }
        }
    }
    if let Some(run) = open {
        out.push(close(k, run, b.body.len(), &live));
    }
    (b.tail.values() == live.as_slice()).then_some(out)
}

/// Read `ins` into the open region: `false` (and `run` unchanged) when it
/// is not linear.
fn step(run: &mut Open, ins: &Instr, slot: &HashMap<Value, usize>, n: usize) -> bool {
    let read = |v: Value| run.form(slot[&v], n).into_owned();
    match ins {
        Instr::Update { op, src, e, .. } => {
            let s = slot[src];
            let Some(f) = linear::expr_under(e, n, &read, run.one_bit)
                .and_then(|fe| linear::update(*op, &run.form(s, n), &fe))
            else {
                return false;
            };
            run.forms[s] = Some(f);
            run.touched[s] = true;
            e.each_value(&mut |v| run.touched[slot[&v]] = true);
        }
        Instr::Swap { src, .. } => {
            let (a, c) = (slot[&src.0], slot[&src.1]);
            let (fa, fc) = (run.form(a, n).into_owned(), run.form(c, n).into_owned());
            (run.forms[a], run.forms[c]) = (Some(fc), Some(fa));
            run.touched[a] = true;
            run.touched[c] = true;
        }
        // a call, a memory access and a park flag end a region: their
        // effects are not GF(2)-linear forms of the variables
        Instr::Call { .. } | Instr::Mem { .. } | Instr::Flag { .. } => return false,
    }
    true
}

/// The region of `run`, which ends before instruction `end`, with the
/// values `live` at its end.
fn close(block: usize, run: Open, end: usize, live: &[Value]) -> Region {
    let slots: Vec<usize> = (0..run.touched.len()).filter(|s| run.touched[*s]).collect();
    let n = 32 * slots.len();
    let forms: Vec<Form> = slots
        .iter()
        .map(|s| {
            let f = run.form(*s, 32 * run.forms.len());
            let rows = (0..32)
                .map(|r| {
                    let mut row = Bits::zero(n);
                    for (j, t) in slots.iter().enumerate() {
                        row.set_word(j, f.rows[r].word(*t));
                    }
                    row
                })
                .collect();
            Form { rows, k: f.k }
        })
        .collect();
    let zero: Vec<u32> = slots.iter().map(|s| run.zero[*s]).collect();
    Region {
        block,
        start: run.start,
        end,
        inputs: slots.iter().map(|s| run.inputs[*s]).collect(),
        outputs: slots.iter().map(|s| live[*s]).collect(),
        map: assemble(&forms, &zero),
        zero,
        slots,
    }
}

/// The map whose slot `i` ends as `forms[i]` (each over the slots'
/// bits), when the start bits of `zero` are 0: such a bit is read
/// nowhere, so it is kept in place (module documentation).
fn assemble(forms: &[Form], zero: &[u32]) -> Affine {
    let n = 32 * forms.len();
    let mut rows = Vec::with_capacity(n);
    let mut c = Bits::zero(n);
    for (i, f) in forms.iter().enumerate() {
        for (r, src) in f.rows[..32].iter().enumerate() {
            let mut row = src.clone();
            if zero[i] >> r & 1 == 1 {
                row.flip(32 * i + r);
            }
            rows.push(row);
        }
        c.set_word(i, f.k);
    }
    Affine { m: Mat { rows }, c }
}

/// The meaning of straight-line `code` on slots that start with the
/// values `inputs` and end with `ends`, when the start bits of `zero`
/// are 0, read as a region under a contract is (the one-bit forms
/// included); `None` when an instruction is not linear, or a slot does
/// not end with its value of `ends`. A synthesis checks its steps
/// against the region's map with it (`crate::serial`), with the same
/// reading as the region's own.
pub fn meaning_under(
    code: &[Instr],
    inputs: &[Value],
    ends: &[Value],
    zero: &[u32],
) -> Option<Affine> {
    let n = 32 * inputs.len();
    let mut forms: Vec<Form> = (0..inputs.len())
        .map(|j| Form::input_under(n, j, zero[j]))
        .collect();
    let mut slot: HashMap<Value, usize> = inputs.iter().enumerate().map(|(i, v)| (*v, i)).collect();
    let mut live = inputs.to_vec();
    for ins in code {
        match ins {
            Instr::Update { op, dst, src, e } => {
                let s = *slot.get(src)?;
                let read = |v: Value| match slot.get(&v) {
                    Some(j) => forms[*j].clone(),
                    None => Form::constant(n, 0),
                };
                let mut known = true;
                e.each_value(&mut |v| known &= slot.contains_key(&v));
                let fe = linear::expr_under(e, n, &read, true).filter(|_| known)?;
                forms[s] = linear::update(*op, &forms[s], &fe)?;
                slot.insert(*dst, s);
                live[s] = *dst;
            }
            Instr::Swap { dst, src } => {
                let (a, c) = (*slot.get(&src.0)?, *slot.get(&src.1)?);
                forms.swap(a, c);
                slot.insert(dst.0, a);
                slot.insert(dst.1, c);
                live[a] = dst.0;
                live[c] = dst.1;
            }
            Instr::Call { .. } | Instr::Mem { .. } | Instr::Flag { .. } => return None,
        }
    }
    (live == ends).then(|| assemble(&forms, zero))
}
