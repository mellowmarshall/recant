//! The one loop of a closed-form erase (#762, [`crate::lift_struct_erase`]):
//! its form read from the checker's own LLVM reading, never from the
//! lifter's stated pass count, and the lemma that gives the loop's counter
//! its value at the exit. Trusted code, pinned by the `lift_erase` tests.
//!
//! **The forms.** The loop block `%b` jumps to itself and leaves when its
//! condition is true.
//! - **Slice length** ([`Form::SliceLen`]): [`crate::lift_load_loop::counter`]
//!   (a 32-bit phi `%i`, 0 by every edge from outside, `%n = add i32 %i, 1`
//!   by the back edge, leaving on `icmp eq %n, %len` of a slice's length),
//!   entered on the false arm of `icmp eq %len, 0`.
//! - **Counter to a constant** ([`Form::Counter`]): a 32-bit phi `%i`, the
//!   same constant `start` by every edge from outside, `%n = add i32 %i, 1`
//!   by the back edge, leaving on `icmp eq i32 %n, end`; `trips` is the
//!   first `j` in `1..=MAX_PASSES` with `start + j == end` (mod 2^32), and
//!   there must be one.
//!
//! **The lemma** ([`slice_lemma`], [`counter_lemma`]). The lifter's counter
//! `k` is 0 on entry and steps by 1 first in each pass, and nothing else
//! writes it ([`crate::lift_loop`]), so at the top of a pass `k` is the
//! passes done. The lemma proves on free words, by induction on the passes,
//! that the pass that leaves is the pass after which `k` is the count
//! (`len`, or `trips`): entry, step and exit implications, as
//! [`crate::lift_load_loop::lemma`] does for the slice load's bound.
//!
//! **The countdown** ([`down_lemma`], #787). A slice loop in the countdown
//! form ([`crate::lift_loop_down`]) has no `k`: `rem` is `len` on entry
//! and 1 less each pass while the phi steps by 1. The lemma proves on free
//! words that `rem = len - i` at a top stays true by the back edge, and
//! that the exit test `rem - 1 == 0` is exactly the branch's `i + 1 ==
//! len`: so the loop leaves when LLVM does, with `i`'s ancilla (`%n`) the
//! length and `rem` 0.

use crate::cert::{Certificate, Claim, two_checks};
use crate::llvm_ir::{Arg as LArg, Func, Kind, Term};
use crate::smtlib::{Script, Sort, and, app, eq, lit, not};
use recant_lift::trips::MAX_PASSES;

/// The form of the loop (module doc).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Form {
    /// A slice counter to the slice's length parameter `len`.
    SliceLen {
        /// The counter phi.
        phi: String,
        /// The length parameter.
        len: String,
    },
    /// A counter from `start` by 1, leaving when its next value is `end`,
    /// after `trips` passes.
    Counter {
        /// The counter phi.
        phi: String,
        /// The phi's start.
        start: u32,
        /// The exit's constant.
        end: u32,
        /// The passes.
        trips: u32,
    },
}

/// Block `b` of `f` in one of the forms (module doc), on the path's branch
/// facts `facts`; `None` if it is in neither.
pub fn form(f: &Func, b: usize, facts: &[(String, bool)]) -> Option<Form> {
    if let Some(c) = crate::lift_load_loop::counter(f, b) {
        return crate::lift_load_loop::nonzero(f, facts, &c.len).then_some(Form::SliceLen {
            phi: c.i,
            len: c.len,
        });
    }
    let blk = &f.blocks[b];
    let Term::CondBr(LArg::Local(c), t, e) = &blk.term else {
        return None;
    };
    if *t == blk.label || *e != blk.label {
        return None;
    }
    let local = |n: &str| blk.insts.iter().find(|i| i.name.as_deref() == Some(n));
    let (n, end) = match &local(c)?.kind {
        Kind::Icmp {
            pred,
            w: 32,
            a: LArg::Local(n),
            b: LArg::Int(end),
            ..
        } if pred == "eq" => (n, u32::try_from(*end).ok()?),
        _ => return None,
    };
    let ni = local(n)?;
    let i = match &ni.kind {
        Kind::Bin {
            op,
            a: LArg::Local(i),
            b: LArg::Int(1),
            ..
        } if op == "add" && ni.width == 32 => i,
        _ => return None,
    };
    let phi = blk.phis.iter().find(|p| p.name == *i)?;
    let mut start = None;
    for (v, l) in &phi.incoming {
        match (l == &blk.label, v) {
            (true, LArg::Local(m)) if m == n => {}
            (false, LArg::Int(s)) if start.is_none_or(|x| x == *s) => start = Some(*s),
            _ => return None,
        }
    }
    let start = u32::try_from(start?).ok()?;
    if phi.width != 32 || !phi.incoming.iter().any(|(_, l)| l == &blk.label) {
        return None;
    }
    let trips = (1..=MAX_PASSES).find(|j| start.wrapping_add(*j as u32) == end)?;
    Some(Form::Counter {
        phi: i.clone(),
        start,
        end,
        trips: u32::try_from(trips).ok()?,
    })
}

/// The lemma of `form` (module doc).
pub fn lemma(form: &Form) -> Result<Certificate, String> {
    match form {
        Form::SliceLen { .. } => slice_lemma(1),
        Form::Counter {
            start, end, trips, ..
        } => counter_lemma(*start, *end, *trips),
    }
}

fn certificate(s: Script, premises: &Script, what: &str, inputs: Vec<String>) -> Certificate {
    Certificate {
        claim: Claim::LiftRule,
        name: format!("lift-rule erase loop exit, {what}"),
        query: two_checks(premises, &s),
        inputs,
        lemmas: Vec::new(),
        refine: None,
    }
}

/// The slice form's lemma, the phi stepping by `step` (1; a test gives near
/// misses): `k` (the passes done) is `i` at each top, and the pass that
/// leaves makes `k + 1` the length.
pub fn slice_lemma(step: u32) -> Result<Certificate, String> {
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt lift-rule lemma: erase loop exit, slice length, step {step}\nclaim: a slice counter from 0 by 1 that leaves when its next value is the length leaves after exactly length passes"
    ));
    let i = s.declare("i", Sort::Bv(32));
    let k = s.declare("k", Sort::Bv(32));
    let len = s.declare("len", Sort::Bv(32));
    let premises = s.clone();
    let zero = lit(32, 0);
    let one = |x: &str| app("bvadd", &[x, &lit(32, 1)]);
    let below = |x: &str| app("bvult", &[x, &len]);
    let n = app("bvadd", &[&i, &lit(32, u64::from(step))]);
    let at = and(&[eq(&k, &i), below(&i)]);
    let entry = app(
        "=>",
        &[
            &not(&eq(&len, &zero)),
            &and(&[eq(&zero, &zero), below(&zero)]),
        ],
    );
    let next = app(
        "=>",
        &[
            &and(&[at.clone(), not(&eq(&n, &len))]),
            &and(&[eq(&one(&k), &n), below(&n)]),
        ],
    );
    let exit = app("=>", &[&and(&[at, eq(&n, &len)]), &eq(&one(&k), &len)]);
    s.assert_named("exit_fails", &not(&and(&[entry, next, exit])));
    Ok(certificate(
        s,
        &premises,
        &format!("slice length, step {step}"),
        vec![i, k, len],
    ))
}

/// The countdown's lemma (module doc), `rem` stepping down by `step` (1;
/// a test gives near misses).
pub fn down_lemma(step: u32) -> Result<Certificate, String> {
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt lift-rule lemma: countdown loop exit, slice length, step {step}\nclaim: a countdown from the length that a slice counter's pass takes 1 from stays the length less the counter, and is 0 after a pass exactly when the counter's next value is the length"
    ));
    let i = s.declare("i", Sort::Bv(32));
    let rem = s.declare("rem", Sort::Bv(32));
    let len = s.declare("len", Sort::Bv(32));
    let premises = s.clone();
    let zero = lit(32, 0);
    // (on entry `rem = len - 0` by `rem ^= len` and `i == 0`: no premise)
    let less = |a: &str, b: &str| app("bvsub", &[a, b]);
    let n = app("bvadd", &[&i, &lit(32, 1)]);
    let next = less(&rem, &lit(32, u64::from(step)));
    let at = eq(&rem, &less(&len, &i));
    let kept = app("=>", &[&at, &eq(&next, &less(&len, &n))]);
    let exit = app("=>", &[&at, &eq(&eq(&next, &zero), &eq(&n, &len))]);
    s.assert_named("exit_fails", &not(&and(&[kept, exit])));
    Ok(Certificate {
        claim: Claim::LiftRule,
        name: format!("lift-rule countdown loop exit, slice length, step {step}"),
        query: two_checks(&premises, &s),
        inputs: vec![i, rem, len],
        lemmas: Vec::new(),
        refine: None,
    })
}

/// The counter form's lemma: `i` is `start + k` and `k <u trips` at each
/// top, and the pass that leaves (`i + 1 == end`) makes `k + 1` `trips`.
pub fn counter_lemma(start: u32, end: u32, trips: u32) -> Result<Certificate, String> {
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt lift-rule lemma: erase loop exit, counter from {start} to {end}, {trips} passes\nclaim: a counter from start by 1 that leaves when its next value is end leaves after exactly trips passes"
    ));
    let i = s.declare("i", Sort::Bv(32));
    let k = s.declare("k", Sort::Bv(32));
    let premises = s.clone();
    let c = |v: u32| lit(32, u64::from(v));
    let one = |x: &str| app("bvadd", &[x, &c(1)]);
    let from = |x: &str| app("bvadd", &[&c(start), x]);
    let below = |x: &str| app("bvult", &[x, &c(trips)]);
    let at = and(&[eq(&i, &from(&k)), below(&k)]);
    let entry = and(&[eq(&c(start), &from(&c(0))), below(&c(0))]);
    let next = app(
        "=>",
        &[
            &and(&[at.clone(), not(&eq(&one(&i), &c(end)))]),
            &and(&[eq(&one(&i), &from(&one(&k))), below(&one(&k))]),
        ],
    );
    let exit = app(
        "=>",
        &[&and(&[at, eq(&one(&i), &c(end))]), &eq(&one(&k), &c(trips))],
    );
    s.assert_named("exit_fails", &not(&and(&[entry, next, exit])));
    Ok(certificate(
        s,
        &premises,
        &format!("counter from {start} to {end}, {trips} passes"),
        vec![i, k],
    ))
}
