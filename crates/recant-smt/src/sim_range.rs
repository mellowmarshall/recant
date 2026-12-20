//! The range contract in the backend certificates (#793): a program with
//! unmasked accesses (`Compiled::unmasked`) is certified only for runs
//! from a store whose `Compiled::bits` masks are 0, and its range facts
//! (`Compiled::facts`, an untrusted tracker's) are claimed, not trusted.
//!
//! - **The premise.** Each query assumes the masked bits 0 at `main`'s
//!   entry (beside the entry-zero contract's words, [`crate::sim_zero`])
//!   and says so in its `claim:` header; with no unmasked access and no
//!   bits, every query is as it was, byte for byte.
//! - **The facts.** Each segment of `main` assumes its block's facts of
//!   its entry words (`begin`: the premise, and it claims its own facts).
//!   Each block a run reaches is claimed to meet its facts of the words
//!   it reaches it with, under the path's guard, so they hold at every
//!   block start of every run from a store that meets the premise.
//! - **The access.** An unmasked access's span (`Span::below`) runs as its
//!   effect, which reads `m[i & (2^k - 1)]`, while its code reads `m[i]`:
//!   forward, `i < 2^k` is claimed of its start under the path's guard;
//!   backward, the undone start must meet it, or the path is one the
//!   forward run cannot take. With `2^k <= msize` (the structural check),
//!   the code reads no word past `msize` either way.
//! - **The backward form** is refused, as under the entry-zero contract.
//! - **Asserted accesses** (#921). With no partial mask (`bits` empty),
//!   each listed access is an asserted one (`recant_backend::ranges`): it
//!   keeps its address and leaves out its guard. Its block's `Below`
//!   facts are claimed at each edge as above (no premise: an assertion's
//!   true label gives the fact, so the claim rests on the run's own
//!   path), and its span claims its index below its bound where it runs.
//!   The `claim:` header says so in its own words; a program under a
//!   partial mask keeps its header byte for byte.
//! - **A block no run reaches** (`Fact::Dead`, #921): `false` is claimed
//!   at each edge into it (each is a fork's never-taken arm, so its guard
//!   is false, or comes from such a block), so no run of the premise
//!   reaches it; its segment assumes `false`, claims nothing, and is left
//!   out of the premise that every segment can run (`begin` is never
//!   one: the structural check).
//! - **A block that only stops** ([`stuck`], #1063): each way out of it
//!   is one no run takes, so its run stops at the next block's entry (or
//!   before); its segment's premise is that it can stop, not that it can
//!   reach a cut, so the premise that every segment can run is not
//!   vacuous where an inverted procedure or a constant index has one.
//! - **Called codes** (#1063, `Compiled::called`). A called code's facts
//!   are as `main`'s asserted ones, by its own blocks: each segment of the
//!   code assumes its block's facts, and claims those of each block it
//!   reaches; its `begin` segment assumes nothing (no caller's premise)
//!   and claims its own. So they hold at every block start of every
//!   activation, at every call depth, and each of its accesses' spans
//!   claims its index below its bound where it runs, forward and
//!   backward, as `main`'s. The `claim:` header lists them in its own
//!   sentence; a program with none keeps its header byte for byte.

use crate::backend_struct::Span;
use crate::pisa::Mach;
use crate::smtlib::{and, app, eq, lit, not};
use recant_backend::ranges::{Called, ExprFact, Fact};
use recant_backend::regs::Home;
use recant_backend::{Compiled, Target};
use recant_mir::ir::{Fork, Link, Proc};
use std::collections::HashMap;
use std::fmt;

struct CalledView<'a>(&'a Called);

impl fmt::Debug for CalledView<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut s = f.debug_struct("Called");
        s.field("target", &self.0.target)
            .field("facts", &self.0.facts)
            .field("unmasked", &self.0.unmasked);
        if !self.0.expr_facts.is_empty() {
            s.field("expr_facts", &self.0.expr_facts);
        }
        s.finish()
    }
}

/// Is `p` under a range contract (bits or unmasked accesses, in `main`
/// or a called code)?
pub(crate) fn under(p: &Compiled) -> bool {
    main_under(p) || !p.called.is_empty()
}

/// Is `main` under a range contract (bits or unmasked accesses)?
fn main_under(p: &Compiled) -> bool {
    !p.bits.is_empty() || !p.unmasked.is_empty()
}

/// The `claim:` header's words on the range contract: empty with none.
pub(crate) fn claim_text(p: &Compiled) -> String {
    let called = match p.called.is_empty() {
        true => String::new(),
        false => {
            let views: Vec<_> = p.called.iter().map(CalledView).collect();
            format!(
                " Under the called codes' asserted range facts (#1063): each block of each called code {views:?} starts with its range facts (claimed at each edge of the code's own segments; its begin block assumes nothing and claims its own, so no caller's premise), and each of its accesses that leaves out its bounds guard reads at an index below its asserted bound, so below msize, claimed where it runs."
            )
        }
    };
    let mut text = main_text(p) + &called;
    if p.facts
        .iter()
        .chain(p.called.iter().flat_map(|c| &c.facts))
        .flatten()
        .any(|f| matches!(f, Fact::OffsetBelow(..)))
    {
        text.push_str(" The offset bounds use 32-bit addition. Independent inverse edge and access claims start at each affected code's end with free words and bound the address before each listed access.");
    }
    if !p.expr_facts.is_empty() || p.called.iter().any(|c| !c.expr_facts.is_empty()) {
        text.push_str(" Expression bounds use 32-bit R-MIR evaluation with 64-bit no-wrap checks at each access. Independent inverse edge and access claims start at each affected code's end with free words and bound the address before each listed access.");
    }
    text
}

/// The `claim:` header's words on `main`'s range contract.
fn main_text(p: &Compiled) -> String {
    match (main_under(p), p.bits.is_empty()) {
        (false, _) => String::new(),
        (true, false) => format!(
            " Under the range contract (#793): every run starts at main's entry with the bits {:?} of each (variable, mask) 0, a premise; each block of main starts with its range facts (claimed at each edge), and each unmasked access {:?} reads below its mask's bound, claimed where it runs.",
            p.bits, p.unmasked
        ),
        (true, true) => format!(
            " Under the asserted range facts (#921): each block of main starts with its range facts {:?} (claimed at each edge, no premise), and each access {:?} that leaves out its bounds guard reads at an index below its asserted bound, so below msize, claimed where it runs.",
            p.facts, p.unmasked
        ),
    }
}

/// The premise of the words `x` at `main`'s entry: each mask's bits 0.
pub(crate) fn premise(p: &Compiled, x: &[String]) -> Vec<String> {
    p.bits
        .iter()
        .filter_map(|(i, k)| x.get(*i).map(|w| (w, k)))
        .map(|(w, k)| eq(&app("bvand", &[w, &lit(32, u64::from(*k))]), &lit(32, 0)))
        .collect()
}

/// The fact `f` of the words `ws`.
fn fact(f: &Fact, ws: &[String]) -> Option<String> {
    let w = |i: usize| ws.get(i).cloned();
    Some(match *f {
        Fact::Below(x, k) => app("bvult", &[&w(x)?, &lit(32, u64::from(k))]),
        Fact::OffsetBelow(x, delta, k) => below(&w(x)?, delta, k),
        Fact::NonZero(x) => not(&eq(&w(x)?, &lit(32, 0))),
        Fact::Sum(a, b, c) => eq(&app("bvadd", &[&w(a)?, &w(b)?]), &w(c)?),
        Fact::Le(a, b) => app("bvule", &[&w(a)?, &w(b)?]),
        Fact::Dead => "false".to_string(),
    })
}

/// Does no run reach code `t`'s block `k` ([`Fact::Dead`], claimed at
/// each edge into it)? Its segment then claims nothing and is left out
/// of the premise that every segment can run.
pub(crate) fn dead(p: &Compiled, t: Target, k: usize) -> bool {
    p.ranged(t)
        .0
        .get(k)
        .is_some_and(|f| f.contains(&Fact::Dead))
}

/// Is label `i` of `link` one no run takes: a fork on a closed condition
/// (`1`, `0 < 2`) whose tail never goes there, or whose head stops a run
/// that comes in by it?
fn never(link: &Link, i: usize) -> bool {
    let closed = |f: &Fork| recant_mir::eval::eval(&f.cond, &|_| None);
    matches!(link, Link::Fork(f) if closed(f).is_some_and(|c| i == usize::from(c != 0)))
}

/// Does every run of block `k` of `p` stop before the next block: does
/// its tail go on, and is each way out one no run takes (#1063: the arm
/// of `if (i < n) skip skip fi 1`, an inverted procedure's array access,
/// or of `if 1 skip skip fi (0 < n)`, an access at a constant index)?
/// Its segment's premise is then that it can stop (module doc).
pub(crate) fn stuck(p: &Proc, k: usize) -> bool {
    let tail = &p.blocks[k].tail;
    let into = |l| {
        let at = p.blocks.iter().find_map(|b| {
            let h = b.head.labels().iter().position(|x| *x == l)?;
            Some((&b.head, h))
        });
        at.is_some_and(|(head, h)| never(head, h))
    };
    let ls = tail.labels();
    !ls.is_empty()
        && ls
            .iter()
            .enumerate()
            .all(|(t, l)| never(tail, t) || into(*l))
}

pub(super) fn expr_fact((e, k): &ExprFact, ws: &[String]) -> Option<String> {
    let mut env = HashMap::new();
    let mut ok = true;
    e.each_value(&mut |v| match ws.get(v.0 as usize) {
        Some(w) => {
            env.insert(v, w.clone());
        }
        None => ok = false,
    });
    if !ok {
        return None;
    }
    let flags = HashMap::new();
    let words = crate::rmir_word::Words {
        proc: "",
        env: &env,
        flags: &flags,
    };
    let term = words.expr(e).ok()?;
    Some(app("bvult", &[&term, &lit(32, u64::from(*k))]))
}

/// Code `t`'s block `k`'s facts of the words `ws`.
fn facts(p: &Compiled, t: Target, k: usize, ws: &[String]) -> Vec<String> {
    let mut out: Vec<String> = p
        .ranged(t)
        .0
        .get(k)
        .into_iter()
        .flatten()
        .filter_map(|f| fact(f, ws))
        .collect();
    out.extend(
        p.ranged_expr(t)
            .get(k)
            .into_iter()
            .flatten()
            .filter_map(|ef| expr_fact(ef, ws)),
    );
    out
}

/// What a segment of code `t`'s block `k` assumes of its entry words
/// `ws`: at `begin`, `main` the premise and a called code nothing (it
/// claims its own facts, [`begun`]); elsewhere its facts.
pub(crate) fn assumed(
    p: &Compiled,
    t: Target,
    k: usize,
    begin: bool,
    ws: &[String],
) -> Vec<String> {
    match (t, begin) {
        (Target::Main, true) => premise(p, ws),
        (_, true) => Vec::new(),
        _ => facts(p, t, k, ws),
    }
}

/// What a `begin` segment claims of its entry words: its own facts.
pub(crate) fn begun(
    p: &Compiled,
    t: Target,
    k: usize,
    begin: bool,
    ws: &[String],
) -> Option<String> {
    let fs = match begin {
        true => facts(p, t, k, ws),
        false => Vec::new(),
    };
    (!fs.is_empty()).then(|| and(&fs))
}

/// The claim that a run of code `t` that reaches block `j` with the
/// words `ws` under guard `g` meets `j`'s facts.
pub(crate) fn reach(
    p: &Compiled,
    t: Target,
    (g, j, ws): (&str, usize, &[String]),
) -> Option<String> {
    let fs = facts(p, t, j, ws);
    (!fs.is_empty()).then(|| app("=>", &[g, &and(&fs)]))
}

/// The unmasked or asserted access `sp`'s bound of `m` at its start:
/// `i < 2^k` (`i < n`), in any code.
pub(crate) fn span_below(m: &Mach, sp: &Span, (homes, first): (&[Home], u32)) -> Option<String> {
    if let Some((i, offset, k)) = sp.below {
        let v = match sp.in_cache.place(homes, i, first) {
            Home::Reg(r) => m.regs[r.index()].clone(),
            Home::Word(a) => m.word(a),
        };
        return Some(below(&v.term(), offset, k));
    }
    let (e, k) = sp.below_expr.as_ref()?;
    let mut env = HashMap::new();
    let mut ok = true;
    e.each_value(
        &mut |v| match sp.in_cache.place(homes, v.0 as usize, first) {
            Home::Reg(r) => match m.regs.get(r.index()) {
                Some(val) => {
                    env.insert(v, val.term());
                }
                None => ok = false,
            },
            Home::Word(a) => {
                env.insert(v, m.word(a).term());
            }
        },
    );
    if !ok {
        return None;
    }
    let flags = HashMap::new();
    let words = crate::rmir_word::Words {
        proc: "",
        env: &env,
        flags: &flags,
    };
    let term = words.expr(e).ok()?;
    Some(app("bvult", &[&term, &lit(32, u64::from(*k))]))
}

fn below(word: &str, offset: u32, bound: u32) -> String {
    let index = match offset {
        0 => word.to_string(),
        n => app("bvadd", &[word, &lit(32, u64::from(n))]),
    };
    app("bvult", &[&index, &lit(32, u64::from(bound))])
}

#[path = "sim_range_inverse.rs"]
pub(crate) mod inverse;
