//! The pass count the lifter states for each in-place loop (#440), under
//! its entry contract: the start store holds the inputs and 0 in every
//! other variable (`crate::consume`, both contracts). From any other
//! store, the loop's state variables start at other words, and the loop
//! can run 2^32 passes (`recant_mir::cost`'s counter rules bound it so).
//!
//! **The rule: a counter to a constant.** The loop's block (a block that
//! jumps to itself, `crate::inplace`) has a phi `i` that starts at a
//! constant `C` (every edge from outside the block gives `C`) and that
//! the back edge gives as `i + S` (`add i, S`, rustc's form, with a
//! constant `S`). Under the contract, `i`'s state variable holds `C` at
//! the entry (it is 0, and the entry edge writes `C`), so pass `p`
//! (counted from 1) ends with `i + S = C + p·S` mod 2^w. The branch's own
//! condition is `icmp eq` of `i + S` with a constant `N`, and the loop
//! leaves when it is true (`for _ in 0..N`, rustc's rotated loop). The
//! count is the first pass `p` with `C + p·S == N`, found by running the
//! counter, at most [`MAX_PASSES`] passes.
//!
//! **The rule: a word shifted right by one until it is odd** (#447,
//! `trips/odd.rs`): Stein's binary GCD, the suite's `gcd`. A loop with no counter
//! to a constant and a phi that the back edge shifts right by one is read
//! so: at most `w` passes when one word's bit 0 is tested and its start is
//! not 0, and `w - 1` when the bit 0 of two words' `or` is tested, its
//! start even and not 0. The path's facts (`crate::relation::Header`)
//! give "not 0" and "even".
//!
//! **Only these forms state a count**, because they are the forms real
//! loops have (`chacha20::rounds`, `gcd`), and so the only ones a test and
//! a mutant check. Every other form waits for a real loop, and the rule
//! refuses it by name, with each part of the exit that is not the form:
//! `the exit's form is not one a lifted loop has yet: …` (an order
//! predicate or `ne`,
//! a loop that leaves when the compare is false, a compare under an `and`
//! or an `or`, the constant on the left), a compare with a value that is
//! no constant, or a value that is no counter's next value. The lifted
//! loops' reasons name these parts (crates/recant-lift/tests/trips.rs).
//!
//! It reads the IR only, and it is a statement, not a proof: recant-smt's
//! `lift_trips` certificate proves it on the LLVM function under the
//! preconditions (an opt-in Z3 test), and for each loop that a real run
//! passes at its count, the count one too small is refuted there. A loop the rule cannot read keeps a reason: no counter,
//! an exit test that reads none, or a compare with a value that is no
//! constant (an input: the contract lets it be any word).

use crate::llvm::{Bin, Function, Op, Operand, Pred, Term};
use crate::relation::Header;

mod odd;

/// The most passes the rule runs a counter for.
pub const MAX_PASSES: u64 = 1 << 16;

/// The statement of one in-place loop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trip {
    /// The LLVM loop block.
    pub block: String,
    /// The store index of the lifter's counter of the loop
    /// ([`Header::counter`]).
    pub counter: usize,
    /// The count, or why the rule has none.
    pub passes: Result<Count, String>,
}

/// A stated pass count, and the IR it is read from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Count {
    /// At most this many passes each time the loop is entered.
    pub n: u64,
    /// The compare that leaves at pass `n`.
    pub exit: String,
    /// The form of the loop the count is read from.
    pub form: Form,
}

/// The form of a counted loop (module doc).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Form {
    /// A counter to a constant (`chacha20::rounds`).
    Counter {
        /// The counter phi.
        phi: String,
        /// Its start.
        start: u32,
        /// Its step.
        step: u32,
    },
    /// One word shifted right by one until it is odd (`odd`).
    Odd {
        /// The word's phi.
        phi: String,
        /// Why its start is not 0, in words.
        nonzero: String,
    },
    /// Two words shifted right by one until their `or` is odd (`odd`).
    OddOr {
        /// The words' phis, in the order the `or` reads them.
        phis: [String; 2],
        /// Why the start of one is not 0, in words.
        nonzero: String,
        /// The fact that makes the `or` of the starts even.
        even: String,
    },
}

/// The statement of each in-place loop of `f` among `headers` (the marks
/// of unrolled iterations have none).
pub(crate) fn state(f: &Function, headers: &[Header]) -> Vec<Trip> {
    headers
        .iter()
        .filter(|h| h.iteration.is_none())
        .map(|h| Trip {
            block: h.block.clone(),
            counter: h.counter,
            passes: count(f, headers, h),
        })
        .collect()
}

/// The statement of the in-place loops of `@name` of `ir`, unrolled as
/// `l` states, over `headers` in place of `l`'s: a test reads the rule on
/// a real loop with a path fact taken away (a near miss of its premise).
pub fn restate(
    ir: &str,
    name: &str,
    l: &crate::Lifted,
    headers: &[Header],
) -> Result<Vec<Trip>, crate::Error> {
    let mut g = crate::parse::function(ir, name)?;
    for u in &l.unrolled {
        g = crate::unroll::unroll(&g, &crate::unroll::find(&g, &u.block)?, u.times)?;
    }
    Ok(state(&g, headers))
}

/// A counter of the loop: its phi, start, step, width and the value of
/// the back edge.
struct Counter<'a> {
    phi: &'a str,
    next: &'a str,
    start: u32,
    step: u32,
    width: u32,
}

/// The count of the loop of header `h` of `f` (module doc), with
/// `headers` every loop's: a counter to a constant, or else, when a word
/// of the loop is shifted right by one, the word shifted until it is odd
/// (`odd`, its reason then).
pub fn count(f: &Function, headers: &[Header], h: &Header) -> Result<Count, String> {
    let label = h.block.as_str();
    let blk = f
        .blocks
        .iter()
        .find(|b| b.label == label)
        .ok_or_else(|| format!("no block `%{label}`"))?;
    match counter(blk) {
        Err(_) if odd::shifts(blk) => odd::count(f, headers, blk, &h.facts),
        by => by,
    }
}

/// The count of loop block `blk` of `f` by a counter to a constant.
fn counter(blk: &crate::llvm::Block) -> Result<Count, String> {
    let label = blk.label.as_str();
    let Term::CondBr(Operand::Local(c), t, _) = &blk.term else {
        return Err(format!("`%{label}` ends with no branch on a value"));
    };
    let def = |n: &str| blk.insts.iter().find(|i| i.name == n);
    // the counters: phis that start at one constant and step by one
    let counters: Vec<Counter> = blk
        .phis
        .iter()
        .filter_map(|p| {
            let mut start = None;
            let mut next = None;
            for (v, from) in &p.incoming {
                match (v, from == label) {
                    (Operand::Local(n), true) => next = Some(n.as_str()),
                    (Operand::Const(k), false) if start.is_none_or(|s| s == *k) => start = Some(*k),
                    _ => return None,
                }
            }
            let next = next?;
            let step = match &def(next)?.op {
                Op::Bin(Bin::Add, Operand::Local(x), Operand::Const(s)) if *x == p.name => *s,
                _ => return None,
            };
            Some(Counter {
                phi: &p.name,
                next,
                start: start?,
                step: step & crate::ops::mask(p.width),
                width: p.width,
            })
        })
        .collect();
    if counters.is_empty() {
        return Err(format!(
            "no phi of `%{label}` starts at a constant and steps by a constant"
        ));
    }
    // the compares whose one value makes the loop leave
    let mut atoms = Vec::new();
    let mut seen = Vec::new();
    leaves(blk, c, *t != label, None, &mut atoms, &mut seen);
    let mut why = Vec::new();
    let mut best: Option<Count> = None;
    for (name, leave, under) in atoms {
        let Some(Op::Icmp(pred, a, b)) = def(name).map(|i| &i.op) else {
            why.push(format!("`%{name}` is no compare"));
            continue;
        };
        // the parts of the exit that are not the one form, and the reads
        // that are no counter against a constant
        let (mut form, mut no) = (Vec::new(), Vec::new());
        if *pred != Pred::Eq {
            let p = format!("{pred:?}").to_lowercase();
            form.push(format!("`icmp {p}`"));
        }
        if !leave {
            form.push("it leaves when the compare is false".to_string());
        }
        if let Some(op) = under {
            form.push(format!("a compare under `{op}`"));
        }
        let read = match (a, b) {
            (Operand::Local(v), Operand::Const(n)) => Some((v, *n)),
            (Operand::Local(x), Operand::Local(y)) => {
                no.push(format!("it compares `%{x}` with `%{y}`, no constant"));
                None
            }
            _ => {
                form.push("the constant on the left".to_string());
                None
            }
        };
        let ctr = read.and_then(|(v, n)| match counters.iter().find(|k| *v == k.next) {
            Some(k) => Some((k, n)),
            None => {
                no.push(format!("it reads `%{v}`, no counter's next value"));
                None
            }
        });
        if !form.is_empty() {
            let f = form.join(", ");
            no.insert(
                0,
                format!("the exit's form is not one a lifted loop has yet ({f})"),
            );
        }
        let found = match (ctr, no.is_empty()) {
            (Some((k, n)), true) => pass(k, n),
            _ => Err(no.join(", and ")),
        };
        match found {
            Ok((ctr, n)) if best.as_ref().is_none_or(|x| n < x.n) => {
                best = Some(Count {
                    n,
                    exit: name.to_string(),
                    form: Form::Counter {
                        phi: ctr.phi.to_string(),
                        start: ctr.start,
                        step: ctr.step,
                    },
                })
            }
            Ok(_) => {}
            Err(e) => why.push(format!("`%{name}`: {e}")),
        }
    }
    best.ok_or_else(|| match why.is_empty() {
        true => format!("the exit test `%{c}` reads no compare"),
        false => why.join("; "),
    })
}

/// The compares under the `i1` value `c` of `blk` whose value `leave`
/// makes the loop leave when `c` is `on`: `c` itself, or the operands of
/// an `and` that leaves when false, or of an `or` that leaves when true,
/// each with the operator it is under (`None`: `c` itself).
fn leaves<'a>(
    blk: &'a crate::llvm::Block,
    c: &'a str,
    on: bool,
    under: Option<&'static str>,
    out: &mut Vec<(&'a str, bool, Option<&'static str>)>,
    seen: &mut Vec<&'a str>,
) {
    if seen.contains(&c) {
        return;
    }
    seen.push(c);
    let op = blk.insts.iter().find(|i| i.name == c && i.width == 1);
    let (x, y, by) = match op.map(|i| &i.op) {
        Some(Op::Bin(Bin::And, Operand::Local(x), Operand::Local(y))) if !on => (x, y, "and"),
        Some(Op::Bin(Bin::Or, Operand::Local(x), Operand::Local(y))) if on => (x, y, "or"),
        _ => return out.push((c, on, under)),
    };
    leaves(blk, x, on, Some(by), out, seen);
    leaves(blk, y, on, Some(by), out, seen);
}

/// The first pass `p` at which counter `ctr`'s next value is `n`: the
/// loop leaves there (the module doc's one form).
fn pass<'a>(ctr: &'a Counter<'a>, n: u32) -> Result<(&'a Counter<'a>, u64), String> {
    let m = crate::ops::mask(ctr.width);
    let mut next = ctr.start;
    for p in 1..=MAX_PASSES {
        next = next.wrapping_add(ctr.step) & m;
        if next == n {
            return Ok((ctr, p));
        }
    }
    Err(format!(
        "does not leave within {MAX_PASSES} passes of counter `%{}`",
        ctr.phi
    ))
}
