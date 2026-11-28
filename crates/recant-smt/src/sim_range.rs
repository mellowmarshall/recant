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

use crate::backend_struct::Span;
use crate::pisa::Mach;
use crate::smtlib::{and, app, eq, lit, not};
use recant_backend::Compiled;
use recant_backend::ranges::Fact;
use recant_backend::regs::Home;

/// Is `p` under a range contract (bits or unmasked accesses)?
pub(crate) fn under(p: &Compiled) -> bool {
    !p.bits.is_empty() || !p.unmasked.is_empty()
}

/// The `claim:` header's words on the range contract: empty with none.
pub(crate) fn claim_text(p: &Compiled) -> String {
    match (under(p), p.bits.is_empty()) {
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
        Fact::NonZero(x) => not(&eq(&w(x)?, &lit(32, 0))),
        Fact::Sum(a, b, c) => eq(&app("bvadd", &[&w(a)?, &w(b)?]), &w(c)?),
        Fact::Le(a, b) => app("bvule", &[&w(a)?, &w(b)?]),
        Fact::Dead => "false".to_string(),
    })
}

/// Does no run reach code `ci`'s block `k` ([`Fact::Dead`], claimed at
/// each edge into it)? Its segment then claims nothing and is left out
/// of the premise that every segment can run.
pub(crate) fn dead(p: &Compiled, ci: usize, k: usize) -> bool {
    ci == 0 && p.facts.get(k).is_some_and(|f| f.contains(&Fact::Dead))
}

/// Block `k`'s facts of the words `ws` (code `ci`: `main` only).
fn facts(p: &Compiled, ci: usize, k: usize, ws: &[String]) -> Vec<String> {
    match ci {
        0 => p
            .facts
            .get(k)
            .into_iter()
            .flatten()
            .filter_map(|f| fact(f, ws))
            .collect(),
        _ => Vec::new(),
    }
}

/// What a segment of code `ci`'s block `k` assumes of its entry words
/// `ws` (`begin`: the premise).
pub(crate) fn assumed(
    p: &Compiled,
    ci: usize,
    k: usize,
    begin: bool,
    ws: &[String],
) -> Vec<String> {
    match (ci, begin) {
        (0, true) => premise(p, ws),
        _ => facts(p, ci, k, ws),
    }
}

/// What a `begin` segment claims of its entry words: its own facts.
pub(crate) fn begun(
    p: &Compiled,
    ci: usize,
    k: usize,
    begin: bool,
    ws: &[String],
) -> Option<String> {
    let fs = match begin {
        true => facts(p, ci, k, ws),
        false => Vec::new(),
    };
    (!fs.is_empty()).then(|| and(&fs))
}

/// The claim that a run of code `ci` that reaches block `j` with the
/// words `ws` under guard `g` meets `j`'s facts.
pub(crate) fn reach(
    p: &Compiled,
    ci: usize,
    (g, j, ws): (&str, usize, &[String]),
) -> Option<String> {
    let fs = facts(p, ci, j, ws);
    (!fs.is_empty()).then(|| app("=>", &[g, &and(&fs)]))
}

/// The unmasked access `sp`'s bound of `m` at its start: `i < 2^k`.
pub(crate) fn span_below(m: &Mach, sp: &Span, (homes, first): (&[Home], u32)) -> Option<String> {
    let (i, k) = sp.below?;
    let v = match sp.in_cache.place(homes, i, first) {
        Home::Reg(r) => m.regs[r.index()].clone(),
        Home::Word(a) => m.word(a),
    };
    Some(app("bvult", &[&v.term(), &lit(32, u64::from(k))]))
}
