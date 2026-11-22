//! Stores at a run-time index (#387, part of #51): `store iN %v, ptr %p`,
//! `%p` a pointer at a run-time index as a run-time load's
//! (`crate::memory`: steps of `N / 8` bytes, the lifter's bound below the
//! words left from the element the pointer steps from), into an array
//! parameter, never a constant global. Such an array is *written*. Every
//! access to it must be at a run-time index: a constant index into it is
//! refused by name (its word would be a scalar input or result, blind to
//! the stores). Each of its words is touched and stored: an input
//! `<param>@<byte>` and a result word, in word order among the others
//! (`crate::memory`).
//!
//! **The program.** The lifted program is `C; out ^= r; inv(C)`, and
//! `inv(C)` must undo every store of `C`, so each store keeps the word it
//! overwrites, and the results are copied out before `inv(C)`:
//!
//! - **The shadow.** `C` starts by moving each word of a written array
//!   from its input variable into the array's shadow, after the arrays in
//!   the data memory: `x <=> m[s + i]` (EXCH, [`fill`]). Every run-time
//!   load and store of the array then reaches the shadow
//!   ([`crate::memory::Memory::reached`]). `inv(C)` ends by moving the
//!   words back, so the inputs are unchanged and the shadow holds what it
//!   held before, whatever that was.
//! - **A store** is one exchange into a history word ([`exchanges`]): `h
//!   ^= v; h <=> m[a]`, `h` a fresh ancilla (0 before). The stored value
//!   goes into `m[a]`, and `h` takes the word it overwrote: `h` is the
//!   history word. `inv(C)` runs the same statements backward at the same
//!   address (its index variable holds the same value there, because
//!   `inv(C)` mirrors `C`): `h <=> m[a]` gives the old word back and
//!   leaves `v` in `h`, and `h ^= v` clears `h`. (#368's design used two
//!   exchanges, `h <=> m[a]` into a cleared history word and then `t ^= v;
//!   t <=> m[a]` through a second ancilla `t`, with a third `t ^= v` that
//!   would leave `t` at `v`. One exchange does the same work: the carrier
//!   comes back holding the old word.)
//! - **A read-modify-write** (a load, an add and a store of one pointer,
//!   with no other use of the load or the add) keeps no history word:
//!   `crate::rmw` lifts it as two exchanges of one carrier around the add.
//! - **The results.** Before `inv(C)`, each word of a written array is
//!   copied from the shadow into its result variable, `out ^= m[s + i]`
//!   (MXOR, [`copy`]), in place of `out ^= r`.
//!
//! **In a loop.** A store in any loop is refused by name ([`in_loop`]).
//! In a loop that runs in place, its history would need a region indexed
//! by the loop's counter. An unrolled loop would lift (a fresh history
//! word per iteration), but the lifted program keeps the unrolled loop's
//! R-MIR loop, which the whole-run `lift` certificate does not encode; the
//! structural check and `lift-sim` (#423) would need a history region
//! indexed by the counter, which no test has shown yet (#51). A loop with
//! no store in a
//! function that stores elsewhere lifts: the fill and each store mark
//! their variable as holding no LLVM value, so a loop's relation never
//! states one there (`crate::relation`, #403).
//!
//! The certificates read the stores apart (recant-smt `llvm_store`): the
//! whole-run `lift` certificate proves the program, its shadow and
//! history words included; the structural check matches the fill, each
//! store and the copies to their templates (recant-smt `lift_store`, #403);
//! `lift-sim` relates the memories at each cut (recant-smt `sim_lift_mem`,
//! #423); `lift-mem` checks the layout with the shadows.

use crate::error::Error;
use crate::memory::{Array, Memory};
use crate::parse::Reader;
use crate::walk::stmt;
use recant_syntax::ast::{BinOp, Expr, ExprKind, MemOp, Name, Stmt, StmtKind, UpdateOp};
use recant_syntax::span::Span;

/// The refusal of a store at a run-time index in a loop (the module
/// documentation), at line `line` of `func`.
pub(crate) fn in_loop(func: &str, line: usize) -> Error {
    Error::Unsupported {
        func: func.to_string(),
        line,
        construct: "a store at a run-time index in a loop (no certificate covers it yet, #51)"
            .into(),
    }
}

/// Give each written array (`written`, with lines) its shadow from data
/// word `base` on, in array order; refuse one that a constant index
/// (`fixed`) also reaches.
pub(crate) fn shadows(
    r: &Reader,
    arrays: &mut [Array],
    written: &[(usize, usize)],
    fixed: &[(usize, usize)],
    mut base: u32,
) -> Result<(), Error> {
    for (k, a) in arrays.iter_mut().enumerate() {
        let Some((_, line)) = written.iter().find(|(w, _)| *w == k) else {
            continue;
        };
        if let Some((_, at)) = fixed.iter().find(|(f, _)| *f == k) {
            return Err(r.unsupported(
                (*line).max(*at),
                format!(
                    "`%{}` at a constant index and stored at a run-time index: one or the other",
                    a.param
                ),
            ));
        }
        a.shadow = Some(base);
        base = base
            .checked_add(a.len())
            .ok_or_else(|| r.unsupported(0, "data memory reaches 2^32 words".into()))?;
    }
    Ok(())
}

/// Add every word of each written array to the stored words (array and
/// byte offset), in word order.
pub(crate) fn words(arrays: &[Array], stored: &mut Vec<(usize, u32, u32)>) {
    for (k, a) in arrays.iter().enumerate() {
        if a.shadow.is_some() {
            let size = a.width / 8;
            stored.extend((0..a.len()).map(|i| (k, i * size, a.width)));
        }
    }
    stored.sort_unstable();
}

/// How many of a return's `n` operands are returned words, not words
/// stored at a constant index.
pub(crate) fn returned(m: &Memory, n: usize) -> usize {
    let fixed = m
        .words
        .iter()
        .filter(|w| w.stored && m.arrays[w.array].shadow.is_none());
    n - fixed.count()
}

/// The result widths of a function whose returns give `rets` (the
/// returned words, then the words stored at a constant index): the
/// returned words, then every stored word's width in word order.
pub(crate) fn widths(m: &Memory, mut rets: Vec<u32>) -> Vec<u32> {
    rets.truncate(returned(m, rets.len()));
    let stored = m.words.iter().filter(|w| w.stored);
    rets.extend(stored.map(|w| w.width));
    rets
}

fn name(t: &str) -> Name {
    Name {
        text: t.to_string(),
        span: Span::default(),
    }
}

fn mem(op: MemOp, x: &str, e: Expr) -> Stmt {
    stmt(StmtKind::Mem { op, x: name(x), e })
}

fn lit(a: u32) -> Expr {
    Expr {
        kind: ExprKind::Lit(a),
        span: Span::default(),
    }
}

/// The address `base + x`.
pub(crate) fn address(base: u32, x: Expr) -> Expr {
    match base {
        0 => x,
        b => crate::ops::bin(BinOp::Add, crate::ops::lit(b), x),
    }
}

/// The address of an access into a `len`-word region at `base` (#490):
/// `base` for a 1-word region, `base + (x & (len - 1))` when `len > 1` is a
/// power of two (`x & (len - 1)` at base 0), else `address(base, x)`.
pub fn bounded_address(base: u32, len: u32, x: Expr) -> Expr {
    match len {
        1 => crate::ops::lit(base),
        n if n > 1 && n.is_power_of_two() => {
            address(base, crate::ops::bin(BinOp::And, x, crate::ops::lit(n - 1)))
        }
        _ => address(base, x),
    }
}

/// `C`'s first statements: each word of each written array from its
/// input variable (`inputs`, in [`Memory::words`] order) into its shadow.
pub(crate) fn fill(m: &Memory, inputs: &[String]) -> Vec<Stmt> {
    m.words
        .iter()
        .zip(inputs)
        .filter_map(|(w, x)| {
            let s = m.arrays[w.array].shadow?;
            Some(mem(MemOp::Exch, x, lit(s + w.index)))
        })
        .collect()
}

/// The copy of stored word `j` (in [`Memory::words`] order of the stored
/// ones) into output `o`: from the shadow for a written array's word, or
/// `None` (the word's value is a return operand).
pub(crate) fn copy(m: &Memory, j: usize, o: &str) -> Option<Stmt> {
    let w = m.words.iter().filter(|w| w.stored).nth(j)?;
    let s = m.arrays[w.array].shadow?;
    Some(mem(MemOp::Xor, o, lit(s + w.index)))
}

/// A store's statements: `h ^= v; h <=> m[a]` (the module
/// documentation), `h` fresh.
pub(crate) fn exchanges(h: &str, a: Expr, v: Expr) -> Vec<Stmt> {
    vec![
        crate::walk::update(UpdateOp::Xor, h, v),
        mem(MemOp::Exch, h, a),
    ]
}
