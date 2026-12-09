//! The entry-zero contract in the backend certificates (#782): a program
//! compiled under it (`Compiled::zero` not empty) is certified only for
//! runs from a store that meets it.
//!
//! - **The premise.** Each query assumes `main`'s contract variables 0 at
//!   its entry, and says so in its `claim:` header; an empty contract
//!   leaves every query as it was, byte for byte.
//! - **The simulation** ([`crate::sim_backend`]). Each segment of `main`
//!   assumes its block's zero set (`Compiled::zeros`, which the structural
//!   check verifies) of its entry words, the whole contract at `begin`, and
//!   claims the zero set of each block it reaches of the words it reaches
//!   it with. Each span runs as its effect from a machine whose
//!   `Span::zero_in` homes are 0: forward, that is claimed under the
//!   path's guard; backward, the undone start must meet it, or the path
//!   is one the forward run cannot take ([`crate::sim_effect`]).
//! - **The cancels** (#786). A span with a variable in `Span::zero_out`
//!   leaves its word 0 where the code ran it: forward, each outcome the
//!   effect runs to claims the variable's word there is 0 under the path's
//!   guard and the outcome's condition ([`span_leaves`]); backward, the end
//!   machine must have it 0, or the path is one the forward run cannot
//!   take. The outcome machine keeps the word's term, so a later update
//!   folds against it as before.
//! - **The backward form** (`backend_backward*`) and the monolithic
//!   backward certificate are refused: their runs start from any store at
//!   `main`'s end, where the contract says nothing.

use crate::backend_cert::BackendError;
use crate::backend_struct::Span;
use crate::pisa::Mach;
use crate::pisa_hook::Replaced;
use crate::pisa_word::{Cond, Val};
use crate::smtlib::{and, app, eq, lit};
use recant_backend::Compiled;
use recant_backend::regs::Home;

/// Refuse the backward form for a program under a contract (module doc).
pub(crate) fn refuse_backward(p: &Compiled, what: &str) -> Result<(), BackendError> {
    match p.zero.is_empty() && !crate::sim_range::under(p) {
        true => Ok(()),
        false => Err(BackendError::Mismatch(format!(
            "{what} does not support an entry-zero contract"
        ))),
    }
}

/// The `claim:` header's words on the contract: empty with none.
pub(crate) fn claim_text(p: &Compiled) -> String {
    let zero = match p.zero.is_empty() {
        true => String::new(),
        false => format!(
            " Under the entry-zero contract (#782): every run starts at main's entry with the variables {:?} 0, a premise; each block of main starts with its zero set 0 (verified by the structural check, claimed at each edge), and each statement's code runs as its effect from its zero set's homes 0, claimed where it runs.",
            p.zero
        ),
    };
    zero + &crate::sim_range::claim_text(p)
}

/// `(= x #x00000000)`.
pub(crate) fn is_zero(x: &str) -> String {
    eq(x, &lit(32, 0))
}

/// The contract's premise of the words `x` at `main`'s entry: `None`
/// with no contract.
pub(crate) fn premise(p: &Compiled, x: &[String]) -> Option<String> {
    let zs: Vec<String> = p
        .zero
        .iter()
        .filter_map(|i| x.get(*i))
        .map(|w| is_zero(w))
        .chain(crate::sim_range::premise(p, x))
        .collect();
    (!zs.is_empty()).then(|| and(&zs))
}

/// The zero set a segment of code `ci`'s block `k` assumes of its entry
/// words (`begin`: the whole contract).
pub(crate) fn assumed(p: &Compiled, ci: usize, k: usize, begin: bool) -> Vec<usize> {
    match (ci, begin) {
        (0, true) => p.zero.clone(),
        (0, false) => p.zeros.get(k).cloned().unwrap_or_default(),
        _ => Vec::new(),
    }
}

/// The claim that a run of code `ci` that reaches block `j` with the
/// words `ws` under guard `g` meets `j`'s zero set: `None` with nothing
/// to claim.
pub(crate) fn reach(
    p: &Compiled,
    ci: usize,
    (g, j, ws): (&str, usize, &[String]),
) -> Option<String> {
    let set = assumed(p, ci, j, false);
    let zs: Vec<String> = set
        .iter()
        .filter_map(|i| ws.get(*i))
        .map(|w| is_zero(w))
        .collect();
    (!zs.is_empty()).then(|| app("=>", &[g, &and(&zs)]))
}

/// The word of `m` at home `h`.
fn at(m: &Mach, h: Home) -> Val {
    match h {
        Home::Reg(r) => m.regs[r.index()].clone(),
        Home::Word(a) => m.word(a),
    }
}

/// The span `sp`'s zero set's words of `m` at its start (forward) that
/// are not 0 as terms, each with its claim that it is 0.
pub(crate) fn span_needs(m: &Mach, sp: &Span, (homes, first): (&[Home], u32)) -> Vec<String> {
    let mut out = Vec::new();
    for &i in &sp.zero_in {
        let v = match sp.in_cache.place(homes, i, first) {
            Home::Reg(r) => Some(&m.regs[r.index()]),
            Home::Word(a) => m.mem.get(&a),
        };
        if let Some(v) = v
            && *v != Val::C(0)
        {
            out.push(is_zero(&v.term()));
        }
    }
    out
}

/// The words of `m` at its end (`sp.out_cache`'s places) of the span
/// `sp`'s cancelled variables (`Span::zero_out`) that are not 0 as terms
/// (module doc, The cancels).
pub(crate) fn span_leaves(m: &Mach, sp: &Span, (homes, first): (&[Home], u32)) -> Vec<String> {
    sp.zero_out
        .iter()
        .map(|i| at(m, sp.out_cache.place(homes, *i, first)))
        .filter(|v| *v != Val::C(0))
        .map(|v| v.term())
        .collect()
}

/// Forward, a cancel's claims (module doc, The cancels): under `guard`
/// and each outcome's condition of `run` that runs `sp` to its end, its
/// cancelled variables' words there are 0.
pub(crate) fn leaves(
    guard: &str,
    sp: &Span,
    run: &[(Cond, Replaced)],
    at: (&[Home], u32),
) -> Vec<String> {
    let mut out = Vec::new();
    for (c, x) in run {
        let Replaced::Run(m) = x else { continue };
        let zs: Vec<String> = span_leaves(m, sp, at).iter().map(|t| is_zero(t)).collect();
        if !zs.is_empty() {
            let g = and(&[guard.to_string(), c.term()]);
            out.push(app("=>", &[&g, &and(&zs)]));
        }
    }
    out
}
