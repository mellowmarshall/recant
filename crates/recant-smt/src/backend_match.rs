//! Injective frame-variable matching at a stop ([`frame_vars`], #676, #737):
//! the part of [`crate::backend_machine::at_stop`] that says where each
//! frame variable's word is, in its frame word or in a distinct pool
//! register.
//!
//! The pool registers' terms and the R-MIR words come from two separate
//! symbolic runs (the PISA-T run's exchanges define their own memory
//! arrays), so a cached variable updated inside a stretch is usually the
//! same value under another name: the syntactic passes miss it, and the
//! exact matching decides it. That matching was a bitmask DP over the pool
//! registers (`2^m` states), which capped the spill pool (#731); it is now
//! the equivalent count form ([`counts`]), `O((k + m) * m)` in size and
//! with no cap.

use crate::smtlib::{Script, Sort, and, app, eq, ite, lit, or};

/// Encode injective frame-variable matching at a stop: each `(at, word)` pair
/// (where `at` is the frame word's SMT term and `word` is the R-MIR variable's
/// SMT term) holds either `at = word` or (`at = 0` and `reg = word`) for
/// pairwise-distinct pool registers `reg` from `pool`.
///
/// Only frame words already holding the constant zero term `(_ bv0 32)` (every
/// cached or swapped-out frame variable in both `pisa::run` and `sim_effect`
/// writes constant 0 to the frame word) may match a pool register; every other
/// frame variable matches its frame word directly (`eq(at, word)`). That keeps
/// the strengthening sound (it implies the general disjunction) and bounds the
/// matching to the currently swapped-out frame words.
///
/// Three passes keep the common case zero-overhead:
/// 1. Non-zero frame words (`at != (_ bv0 32)`) and syntactic home matches
///    (`at == word`) emit `eq(at, word)` directly, consuming no pool register.
/// 2. Remaining (`at == (_ bv0 32)`) syntactic pool matches (`reg == word`)
///    greedily claim `reg`; swapping any other variable off `reg` preserves
///    satisfiability and injectivity (`at_i = 0 ∧ reg = w_i` means `H(i)` gives
///    `w_i = 0` so `P(j, reg) ⇒ H(j)`, and `P(i, r')` gives `r' = reg` so
///    `P(j, reg) ⇒ P(j, r')`).
/// 3. Remaining `k` zero-frame variables against `m` unclaimed nonzero pool
///    registers (zero pool registers are pruned since `0 = w` is already `H`):
///    `m == 0` forces `0 = w`; `k == 1` emits one `or`; `k >= 2` the exact
///    count form ([`counts`]), equivalent to the injective matching.
pub(crate) fn frame_vars(
    s: &mut Script,
    frame_vars: &[(String, &str)],
    mut pool: Vec<String>,
    out: &mut Vec<String>,
) {
    let zero = lit(32, 0);
    pool.retain(|r| *r != zero);

    // Pass 1: syntactic home match or non-zero frame word (not swapped out).
    let mut after_p1: Vec<&str> = Vec::new();
    for (at, word) in frame_vars {
        if at.as_str() == *word || *at != zero {
            out.push(eq(at, word));
        } else {
            after_p1.push(*word);
        }
    }

    // Pass 2: greedy syntactic pool match for zero frame words.
    let mut rem: Vec<&str> = Vec::new();
    for word in after_p1 {
        if let Some(pos) = pool.iter().position(|r| r == word) {
            let reg = pool.remove(pos);
            out.push(eq(&reg, word));
        } else {
            rem.push(word);
        }
    }

    // Pass 3: exact injective matching of remaining zero-frame vars against unclaimed pool regs.
    let (k, m) = (rem.len(), pool.len());
    if k == 0 {
        return;
    }
    if m == 0 {
        for word in rem {
            out.push(eq(&zero, word));
        }
        return;
    }
    if k == 1 {
        let word = rem[0];
        let mut alts = Vec::with_capacity(1 + m);
        alts.push(eq(&zero, word));
        alts.extend(pool.iter().map(|r| eq(r, word)));
        out.push(or(&alts));
        return;
    }
    out.push(counts(s, &rem, &pool));
}

/// The `bvadd` of `ts` (one term as itself).
fn sum(ts: &[String]) -> String {
    match ts {
        [t] => t.clone(),
        _ => app("bvadd", &ts.iter().map(String::as_str).collect::<Vec<_>>()),
    }
}

/// The exact matching of `rem` (`k >= 2` words) into `pool` (`m >= 1`
/// nonzero registers) by counting equal values:
///
/// - **cover:** each word is 0 or equals some pool register;
/// - **count:** each pool register `r` is 0, or no more words equal `r`
///   than pool registers do (`r` itself included).
///
/// Equivalent to the injective matching: equality splits the words and the
/// registers into classes of one value, and a word of value `v != 0` can
/// take exactly the registers of value `v` (a word of value 0 takes its
/// home). Given a matching, the words of a class `v != 0` sit in distinct
/// registers of that class, so both parts hold. Given both, a class
/// `v != 0` with a word has a register (cover), and that register's count
/// says the class has at least as many registers as words, so its words
/// take distinct ones; the classes are disjoint, so the whole assignment is
/// injective.
///
/// Each word–register equality is defined once (`sp`) and shared by both
/// parts; a count is a `bvadd` of `ite`s, wide enough for `max(k, m)`. The
/// form is `O((k + m) * m)` in size.
fn counts(s: &mut Script, rem: &[&str], pool: &[String]) -> String {
    let zero = lit(32, 0);
    let (k, m) = (rem.len(), pool.len());
    let width = (usize::BITS - k.max(m).leading_zeros()).max(1);
    let (one, none) = (lit(width, 1), lit(width, 0));
    let bit = |b: &str| ite(b, &one, &none);
    let pe: Vec<Vec<String>> = rem
        .iter()
        .map(|w| {
            pool.iter()
                .map(|r| s.define("sp", Sort::Bool, &eq(r, w)))
                .collect()
        })
        .collect();
    let mut all = Vec::with_capacity(k + m);
    for (i, w) in rem.iter().enumerate() {
        let mut alts = Vec::with_capacity(1 + m);
        alts.push(eq(&zero, w));
        alts.extend(pe[i].iter().cloned());
        all.push(or(&alts));
    }
    for (p, r) in pool.iter().enumerate() {
        let words: Vec<String> = pe.iter().map(|row| bit(&row[p])).collect();
        let mut regs = vec![one.clone()];
        regs.extend(
            pool.iter()
                .enumerate()
                .filter(|(q, _)| *q != p)
                .map(|(_, o)| bit(&eq(r, o))),
        );
        let le = app("bvule", &[&sum(&words), &sum(&regs)]);
        all.push(or(&[eq(r, &zero), le]));
    }
    and(&all)
}
