//! Ground 32-bit product lemmas for [`crate::smtlib::abstract_products`] (#596,
//! #600). Trusted code.
//!
//! When plain [`crate::smtlib::abstract_products`] leaves `mul32` wholly
//! uninterpreted, Z3 can choose a witness that violates basic `bvmul`
//! identities needed by `kernels::ops_signed` (`1 * x = x`, `0 * x = 0`, and
//! `2^k * x = x << k`, including `(1 <<s (n & 31)) * x = x << (n & 31)`).
//!
//! [`abstract_product_lemmas`] adds a standalone `QF_BV` check before the
//! claim's `(reset)` proving universally over all 32-bit `x, y` that `(bvmul x y)`
//! satisfies zero annihilation and multiplication by each power of two `2^k`
//! (`k` in `0..32`, covering `1` at `k = 0`), and asserts those ground
//! consequences for each `(mul32 a b)` term in the claim's script. Any model of
//! the exact query interprets `mul32` as `bvmul`, which satisfies every
//! asserted implication once the universal `QF_BV` check answers `unsat`; so
//! `unsat` of the claim checks (with exact premises `sat`) proves the exact
//! claim.

use std::collections::BTreeSet;
use std::fmt::Write;

/// Bound on unique `(mul32 a b)` pairs instantiated (`32 * 66 = 2,112` ground
/// clauses), keeping unrolled-loop queries well within Z3's `-memory:1024`.
pub const MAX_MUL32_PAIRS: usize = 32;

/// Maximum parenthesis nesting depth accepted on any SMT-LIB command line.
pub const MAX_SEXP_DEPTH: usize = 256;

#[cfg(test)]
std::thread_local! {
    static TEST_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static TEST_WRITES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn reset_test_calls() {
    TEST_CALLS.with(|c| c.set(0));
    TEST_WRITES.with(|c| c.set(0));
}

#[cfg(test)]
pub(crate) fn test_calls() -> usize {
    TEST_CALLS.with(std::cell::Cell::get)
}

/// `query`'s [`crate::smtlib::abstract_products`] form with the universal
/// `QF_BV` 32-bit `bvmul` check and its ground `(mul32 a b)` consequences, or
/// `None` when the query exceeds [`crate::smtlib::MAX_QUERY_BYTES`], does not
/// define `mul32` as exact `bvmul`, has zero or more than [`MAX_MUL32_PAIRS`]
/// unique `(mul32 a b)` calls in its claim script, exceeds [`MAX_SEXP_DEPTH`],
/// or holds syntax this reader refuses.
pub fn abstract_product_lemmas(query: &str) -> Option<String> {
    #[cfg(test)]
    TEST_CALLS.with(|c| c.set(c.get() + 1));
    if query.len() > crate::smtlib::MAX_QUERY_BYTES {
        return None;
    }
    let mul32_exact = crate::smtlib::mul_exact(32);
    let (_, q_rest) = query.split_once("(reset)\n")?;
    if !q_rest.lines().any(|l| l == mul32_exact) {
        return None;
    }
    let ab = crate::smtlib::abstract_products(query)?;
    let (premises, rest) = ab.split_once("(reset)\n")?;
    if !premises.ends_with("(check-sat)\n")
        || premises.matches("(check-sat)").count() != 1
        || !rest.contains("(mul32 ")
    {
        return None;
    }
    let cut = match rest.find("\n(push)\n") {
        Some(at) => at,
        None => {
            let at = rest.find("\n(check-sat)\n")?;
            if &rest[at + 1..] != "(check-sat)\n" {
                return None;
            }
            at
        }
    };
    let (before, after) = (&rest[..cut], &rest[cut + 1..]);
    let univ = universal_mul32_check();
    let base_len = premises
        .len()
        .checked_add("(reset)\n".len())?
        .checked_add(univ.len())?
        .checked_add(before.len())?
        .checked_add(1)?
        .checked_add(after.len())?;
    let mut visited = 0usize;
    let (pairs, total_len) = scan_claim(before, after, base_len, &mut visited)?;
    let mut out = String::with_capacity(total_len);
    out.push_str(premises);
    out.push_str("(reset)\n");
    out.push_str(&univ);
    out.push_str(before);
    out.push('\n');
    for (a, b) in &pairs {
        write_pair_laws(&mut out, a, b);
    }
    out.push_str(after);
    assert_eq!(out.len(), total_len);
    Some(out)
}

enum FrameKind {
    NeedHead,
    App,
    Mul {
        argc: u8,
        a1: (usize, usize),
        a2: (usize, usize),
    },
}

struct Frame {
    in_mul: bool,
    kind: FrameKind,
    child_open: usize,
}

struct Acc<'a> {
    pairs: Vec<(&'a str, &'a str)>,
    seen: BTreeSet<(&'a str, &'a str)>,
    total_len: usize,
    stack: Vec<Frame>,
}

impl<'a> Acc<'a> {
    fn record(&mut self, a: &'a str, b: &'a str) -> Option<()> {
        if self.seen.insert((a, b)) {
            if self.pairs.len() == MAX_MUL32_PAIRS {
                return None;
            }
            self.total_len = self.total_len.checked_add(pair_ground_bytes(a, b)?)?;
            if self.total_len > crate::smtlib::MAX_QUERY_BYTES {
                return None;
            }
            self.pairs.push((a, b));
        }
        Some(())
    }
}

fn skip_ws(b: &[u8], mut i: usize) -> usize {
    while i < b.len() && b[i].is_ascii_whitespace() {
        i += 1;
    }
    i
}

fn bad_char(c: u8) -> bool {
    matches!(c, b'|' | b'"' | b';')
}

fn read_atom(line: &str, from: usize) -> Option<(&str, usize)> {
    let b = line.as_bytes();
    let i = skip_ws(b, from);
    if i >= b.len() || matches!(b[i], b'(' | b')') {
        return None;
    }
    let mut end = i;
    while end < b.len() && !b[end].is_ascii_whitespace() && !matches!(b[end], b'(' | b')') {
        if bad_char(b[end]) {
            return None;
        }
        end += 1;
    }
    Some((&line[i..end], end))
}

/// Zero-allocation S-expression span reader enforcing [`MAX_SEXP_DEPTH`].
fn read_sexp(line: &str, from: usize, base_depth: usize) -> Option<(&str, usize)> {
    let b = line.as_bytes();
    let start = skip_ws(b, from);
    if start >= b.len() || b[start] == b')' {
        return None;
    }
    if b[start] != b'(' {
        return read_atom(line, start);
    }
    let (mut depth, mut k) = (0usize, start);
    while k < b.len() {
        match b[k] {
            c if bad_char(c) => return None,
            b'(' => {
                if base_depth + depth == MAX_SEXP_DEPTH {
                    return None;
                }
                depth += 1;
            }
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some((&line[start..=k], k + 1));
                }
            }
            _ => {}
        }
        k += 1;
    }
    None
}

fn expect_line_end(b: &[u8], from: usize) -> Option<()> {
    let k = skip_ws(b, from);
    (k + 1 == b.len() && b[k] == b')').then_some(())
}

/// Streaming O(`MAX_SEXP_DEPTH`) term validator and `(mul32 a b)` pair collector.
fn scan_term<'a>(line: &'a str, from: usize, acc: &mut Acc<'a>) -> Option<usize> {
    let b = line.as_bytes();
    let start = skip_ws(b, from);
    if start >= b.len() || b[start] == b')' {
        return None;
    }
    if b[start] != b'(' {
        let (atom, end) = read_atom(line, start)?;
        return (atom != "mul32").then_some(end);
    }
    acc.stack.clear();
    acc.stack.push(Frame {
        in_mul: false,
        kind: FrameKind::NeedHead,
        child_open: 0,
    });
    let mut k = start + 1;
    loop {
        k = skip_ws(b, k);
        let c = *b.get(k)?;
        if c == b'(' {
            if 1 + acc.stack.len() == MAX_SEXP_DEPTH {
                return None;
            }
            let top = acc.stack.last_mut()?;
            let child_in_mul = match &mut top.kind {
                FrameKind::NeedHead => {
                    let im = top.in_mul;
                    top.kind = FrameKind::App;
                    im
                }
                FrameKind::App => top.in_mul,
                FrameKind::Mul { argc, .. } => {
                    if *argc >= 2 {
                        return None;
                    }
                    top.child_open = k;
                    true
                }
            };
            acc.stack.push(Frame {
                in_mul: child_in_mul,
                kind: FrameKind::NeedHead,
                child_open: 0,
            });
            k += 1;
        } else if c == b')' {
            let done = acc.stack.pop()?;
            match done.kind {
                FrameKind::NeedHead => return None,
                FrameKind::App => {}
                FrameKind::Mul { argc, a1, a2 } => {
                    if argc != 2 {
                        return None;
                    }
                    acc.record(&line[a1.0..a1.1], &line[a2.0..a2.1])?;
                }
            }
            let end = k + 1;
            let Some(parent) = acc.stack.last_mut() else {
                return Some(end);
            };
            if let FrameKind::Mul { argc, a1, a2 } = &mut parent.kind {
                if *argc == 0 {
                    *a1 = (parent.child_open, end);
                    *argc = 1;
                } else {
                    *a2 = (parent.child_open, end);
                    *argc = 2;
                }
            }
            k = end;
        } else {
            let (atom, end) = read_atom(line, k)?;
            let top = acc.stack.last_mut()?;
            if matches!(top.kind, FrameKind::NeedHead) {
                if matches!(atom, "let" | "forall" | "exists" | "match" | "par")
                    || (top.in_mul && atom == "!")
                {
                    return None;
                }
                top.kind = if atom == "mul32" {
                    FrameKind::Mul {
                        argc: 0,
                        a1: (0, 0),
                        a2: (0, 0),
                    }
                } else {
                    FrameKind::App
                };
            } else {
                if atom == "mul32" {
                    return None;
                }
                if let FrameKind::Mul { argc, a1, a2 } = &mut top.kind {
                    match *argc {
                        0 => {
                            *a1 = (k, end);
                            *argc = 1;
                        }
                        1 => {
                            *a2 = (k, end);
                            *argc = 2;
                        }
                        _ => return None,
                    }
                }
            }
            k = end;
        }
    }
}

/// Scan `(before, after)` lines with zero tree allocation, enforcing pair, byte, and depth bounds.
fn scan_claim<'a>(
    before: &'a str,
    after: &'a str,
    total_len: usize,
    visited: &mut usize,
) -> Option<(Vec<(&'a str, &'a str)>, usize)> {
    if total_len > crate::smtlib::MAX_QUERY_BYTES {
        return None;
    }
    let mul32_decl = crate::smtlib::mul_decl(32);
    let mut mul32_decls = 0usize;
    let mut acc = Acc {
        pairs: Vec::new(),
        seen: BTreeSet::new(),
        total_len,
        stack: Vec::new(),
    };
    for (in_after, line) in before
        .lines()
        .map(|l| (false, l))
        .chain(after.lines().map(|l| (true, l)))
    {
        if line.is_empty() || line.trim_start().starts_with(';') {
            continue;
        }
        *visited += 1;
        let b = line.as_bytes();
        if b.first() != Some(&b'(') {
            return None;
        }
        let (head, i) = read_atom(line, 1)?;
        let end = match (in_after, head) {
            (false, "set-logic") => {
                let (logic, i) = read_atom(line, i)?;
                if !matches!(logic, "QF_UFBV" | "QF_AUFBV") {
                    return None;
                }
                i
            }
            (false, "declare-const") => {
                let (name, i) = read_atom(line, i)?;
                let (sort, i) = read_sexp(line, i, 1)?;
                if name == "mul32" || sort.contains("mul32") {
                    return None;
                }
                i
            }
            (false, "declare-fun") if line == mul32_decl => {
                mul32_decls += 1;
                b.len() - 1
            }
            (false, "declare-fun") => {
                let (name, i) = read_atom(line, i)?;
                let (params, i) = read_sexp(line, i, 1)?;
                let (sort, i) = read_sexp(line, i, 1)?;
                if name == "mul32" || params.contains("mul32") || sort.contains("mul32") {
                    return None;
                }
                i
            }
            (false, "define-fun") => {
                let (name, i) = read_atom(line, i)?;
                let (params, i) = read_sexp(line, i, 1)?;
                let (sort, i) = read_sexp(line, i, 1)?;
                if name == "mul32" || params != "()" || sort.contains("mul32") {
                    return None;
                }
                scan_term(line, i, &mut acc)?
            }
            (true, "push" | "pop" | "check-sat") => i,
            (_, "assert") => scan_term(line, i, &mut acc)?,
            _ => return None,
        };
        expect_line_end(b, end)?;
    }
    (mul32_decls == 1 && !acc.pairs.is_empty()).then_some((acc.pairs, acc.total_len))
}

/// Exact byte length of the 66 `(assert ...)\n` lines written for `(a, b)`.
fn pair_ground_bytes(a: &str, b: &str) -> Option<usize> {
    static BASE: recant_meter::Once<usize> = recant_meter::Once::new();
    let base = *BASE.get_or_init(|| {
        let mut s = String::new();
        for law in mul32_laws("", "", "(mul32  )") {
            let _ = writeln!(s, "(assert {law})");
        }
        s.len()
    });
    a.len()
        .checked_add(b.len())?
        .checked_mul(131)?
        .checked_add(base)
}

/// The 66 32-bit product laws instantiated at `(a, b)` with product term `prod`.
pub fn mul32_laws(a: &str, b: &str, prod: &str) -> Vec<String> {
    let mut out = Vec::with_capacity(66);
    out.push(format!("(=> (= {a} (_ bv0 32)) (= {prod} (_ bv0 32)))"));
    out.push(format!("(=> (= {b} (_ bv0 32)) (= {prod} (_ bv0 32)))"));
    for k in 0..32u32 {
        let p = 1u32 << k;
        out.push(format!(
            "(=> (= {a} (_ bv{p} 32)) (= {prod} (bvshl {b} (_ bv{k} 32))))"
        ));
        out.push(format!(
            "(=> (= {b} (_ bv{p} 32)) (= {prod} (bvshl {a} (_ bv{k} 32))))"
        ));
    }
    out
}

/// The universal `QF_BV` proof obligation for the 66 32-bit `bvmul` laws
/// (`unsat` proves them for every `x, y : (_ BitVec 32)`).
pub fn universal_mul32_check() -> String {
    let laws = mul32_laws("x", "y", "(bvmul x y)").join(" ");
    format!(
        "(set-logic QF_BV)\n\
         (declare-const x (_ BitVec 32))\n\
         (declare-const y (_ BitVec 32))\n\
         (assert (not (and {laws})))\n\
         (check-sat)\n\
         (reset)\n"
    )
}

/// Append the 66 ground `mul32` instances of [`mul32_laws`] for `(a, b)` to `out`.
fn write_pair_laws(out: &mut String, a: &str, b: &str) {
    #[cfg(test)]
    TEST_WRITES.with(|c| c.set(c.get() + 1));
    for law in mul32_laws(a, b, &format!("(mul32 {a} {b})")) {
        let _ = writeln!(out, "(assert {law})");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn early_pair_and_byte_limits_stop_before_full_scan_or_law_allocation() {
        let mut before = format!(
            "(set-logic QF_UFBV)\n(declare-const a (_ BitVec 32))\n{}\n",
            crate::smtlib::mul_decl(32)
        );
        for i in 0..500 {
            let _ = writeln!(
                before,
                "(define-fun m{i} () (_ BitVec 32) (mul32 (_ bv{i} 32) a))"
            );
        }
        let mut visited = 0;
        assert!(scan_claim(&before, "(check-sat)\n", 100, &mut visited).is_none());
        assert_eq!(visited, 3 + MAX_MUL32_PAIRS + 1);
        let mut vis0 = 0;
        assert!(
            scan_claim(
                &before,
                "(check-sat)\n",
                crate::smtlib::MAX_QUERY_BYTES,
                &mut vis0
            )
            .is_none()
        );
        let mut vis_over = 0;
        assert!(
            scan_claim(
                &before,
                "(check-sat)\n",
                crate::smtlib::MAX_QUERY_BYTES + 1,
                &mut vis_over
            )
            .is_none()
        );
        assert_eq!(vis_over, 0);
        let bad_decl = "(set-logic QF_UFBV)\n(declare-const a (_ BitVec 32))\n(declare-fun mul32 ((_ BitVec 32)) (_ BitVec 32))\n(define-fun m0 () (_ BitVec 32) (mul32 a a))";
        assert!(scan_claim(bad_decl, "(check-sat)\n", 100, &mut 0).is_none());

        // Single wide line with 500 distinct pairs stops streaming at the 33rd pair
        // with bounded stack capacity (no per-atom / per-list tree allocation).
        let mut wide = String::from("(assert (and");
        for i in 0..500 {
            let _ = write!(wide, " (= (mul32 a (_ bv{i} 32)) a)");
        }
        wide.push_str("))");
        let mut acc = Acc {
            pairs: Vec::new(),
            seen: BTreeSet::new(),
            total_len: 100,
            stack: Vec::new(),
        };
        assert!(scan_term(&wide, 8, &mut acc).is_none());
        assert_eq!(acc.pairs.len(), MAX_MUL32_PAIRS);
        assert!(acc.stack.capacity() <= 16);

        reset_test_calls();
        let big = format!("a{}", "x".repeat(1_100_000));
        let q = format!(
            "(set-logic QF_BV)\n(check-sat)\n(reset)\n(set-logic QF_BV)\n{}\n\
             (declare-const {big} (_ BitVec 32))\n\
             (assert (= (mul32 (_ bv1 32) {big}) {big}))\n(check-sat)\n",
            crate::smtlib::mul_exact(32)
        );
        assert!(q.len() < crate::smtlib::MAX_QUERY_BYTES);
        assert!(abstract_product_lemmas(&q).is_none());
        assert_eq!(TEST_WRITES.with(std::cell::Cell::get), 0);
    }
}
