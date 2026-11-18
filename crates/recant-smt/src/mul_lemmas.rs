//! Ground 32-bit product lemmas for [`crate::smtlib::abstract_products`] (#596).
//!
//! A lowered R-MIR or PISA-T program encodes `0/1` branchless selects and
//! variable left shifts as 32-bit products (`t * x` with `t <= 1`, and
//! `a * rotl(1, n & 31)`). When a function also holds a general 32-bit product
//! (`kernels::ops_signed`), plain [`crate::smtlib::abstract_products`] leaves
//! `mul32` uninterpreted without those two identities, while the exact `QF_BV`
//! query bit-blasts the general multiplier.
//!
//! [`abstract_product_lemmas`] keeps `mul32` uninterpreted, proves in the same
//! solver run (`QF_BV`, between `(reset)` commands) that 32-bit `bvmul`
//! satisfies zero annihilation and multiplication by each power of two `2^k`
//! (`k` in `0..32`, covering `1` at `k = 0`), and asserts those ground
//! consequences for each `(mul32 a b)` term in the claim's script. Any model of
//! the exact query interprets `mul32` as `bvmul`, which satisfies every
//! asserted implication once the universal `QF_BV` check answers `unsat`; so
//! `unsat` of the claim checks (with exact premises `sat`) proves the exact
//! claim.

use std::fmt::Write;

/// The exact `mul32` definition [`crate::smtlib::Script::new`] writes.
const MUL32_EXACT: &str =
    "(define-fun mul32 ((a (_ BitVec 32)) (b (_ BitVec 32))) (_ BitVec 32) (bvmul a b))";

/// The uninterpreted `mul32` declaration [`crate::smtlib::abstract_products`] writes.
const MUL32_DECL: &str = "(declare-fun mul32 ((_ BitVec 32) (_ BitVec 32)) (_ BitVec 32))";

/// Bound on unique `(mul32 a b)` pairs instantiated (`32 * 66 = 2,112` ground
/// clauses), keeping unrolled-loop queries well within Z3's `-memory:1024`.
pub const MAX_MUL32_PAIRS: usize = 32;

/// `query`'s [`crate::smtlib::abstract_products`] form with the universal
/// `QF_BV` 32-bit `bvmul` check and its ground `(mul32 a b)` consequences, or
/// `None` when the query does not define `mul32` as exact `bvmul`, has zero or
/// more than [`MAX_MUL32_PAIRS`] unique `(mul32 a b)` calls in its claim
/// script, or holds syntax this reader refuses (quoted symbols, strings,
/// multi-line forms, binders, non-script commands, local declarations after
/// `cut`, or an oversized result).
pub fn abstract_product_lemmas(query: &str) -> Option<String> {
    let (_, q_rest) = query.split_once("(reset)\n")?;
    if !q_rest.lines().any(|l| l == MUL32_EXACT) {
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
    let mut mul32_decls = 0usize;
    let mut pairs: Vec<(&str, &str)> = Vec::new();
    for (in_after, line) in before
        .lines()
        .map(|l| (false, l))
        .chain(after.lines().map(|l| (true, l)))
    {
        if line.is_empty() || line.trim_start().starts_with(';') {
            continue;
        }
        if line.contains(['|', '"', ';']) || balanced(line) != Some(line) {
            return None;
        }
        let inner = line.strip_prefix('(')?.strip_suffix(')')?;
        let parts = items(inner)?;
        let [head, rest_items @ ..] = parts.as_slice() else {
            return None;
        };
        match (in_after, *head, rest_items) {
            (false, "set-logic", ["QF_UFBV" | "QF_AUFBV"]) => {}
            (false, "declare-const", [name, sort])
                if *name != "mul32" && !sort.contains("mul32") => {}
            (false, _, _) if line == MUL32_DECL => mul32_decls += 1,
            (false, "declare-fun", [name, params, sort])
                if *name != "mul32" && !params.contains("mul32") && !sort.contains("mul32") => {}
            (false, "define-fun", [name, "()", sort, body])
                if *name != "mul32" && !sort.contains("mul32") =>
            {
                walk_sexp(body, &mut pairs)?;
            }
            (true, "push" | "pop" | "check-sat", []) => {}
            (_, "assert", [term]) => walk_sexp(term, &mut pairs)?,
            _ => return None,
        }
    }
    if mul32_decls != 1 || pairs.is_empty() || pairs.len() > MAX_MUL32_PAIRS {
        return None;
    }
    let out = format!(
        "{premises}(reset)\n{}{before}\n{}{after}",
        universal_mul32_check(),
        ground_mul32_instances(&pairs),
    );
    (out.len() <= crate::smtlib::MAX_QUERY_BYTES).then_some(out)
}

/// Inspect `s` for binder heads, bare `mul32` atoms, and `(mul32 a b)` calls.
fn walk_sexp<'a>(s: &'a str, pairs: &mut Vec<(&'a str, &'a str)>) -> Option<()> {
    if !s.starts_with('(') {
        return (s != "mul32").then_some(());
    }
    let inner = s.strip_prefix('(')?.strip_suffix(')')?;
    let list = items(inner)?;
    let [head, args @ ..] = list.as_slice() else {
        return None;
    };
    if matches!(*head, "let" | "forall" | "exists" | "match" | "par") {
        return None;
    }
    if *head == "mul32" {
        let [a, b] = args else {
            return None;
        };
        walk_sexp(a, pairs)?;
        walk_sexp(b, pairs)?;
        if !pairs.contains(&(*a, *b)) {
            pairs.push((*a, *b));
        }
        return Some(());
    }
    walk_sexp(head, pairs)?;
    for arg in args {
        walk_sexp(arg, pairs)?;
    }
    Some(())
}

/// The balanced parenthesized prefix of `s`.
fn balanced(s: &str) -> Option<&str> {
    let b = s.as_bytes();
    if b.first().copied()? != b'(' {
        return None;
    }
    let mut depth = 0usize;
    for (i, &ch) in b.iter().enumerate() {
        match ch {
            b'(' => depth += 1,
            b')' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(&s[..=i]);
                }
            }
            _ => {}
        }
    }
    None
}

/// The top-level SMT-LIB items of `s` (no quotes, pipes or comments).
fn items(s: &str) -> Option<Vec<&str>> {
    let b = s.as_bytes();
    let (mut out, mut i) = (Vec::new(), 0);
    while i < b.len() {
        if b[i].is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if b[i] == b')' {
            return None;
        }
        let item = match b[i] {
            b'(' => {
                let whole = balanced(&s[i..])?;
                i += whole.len();
                whole
            }
            _ => {
                let start = i;
                while i < b.len() && !b[i].is_ascii_whitespace() && !matches!(b[i], b'(' | b')') {
                    i += 1;
                }
                &s[start..i]
            }
        };
        out.push(item);
    }
    Some(out)
}

/// The universal `QF_BV` proof obligation for the 66 32-bit `bvmul` laws
/// (`unsat` proves them for every `x, y : (_ BitVec 32)`).
pub fn universal_mul32_check() -> String {
    let mut laws = String::from(
        "(=> (= x (_ bv0 32)) (= (bvmul x y) (_ bv0 32))) \
         (=> (= y (_ bv0 32)) (= (bvmul x y) (_ bv0 32)))",
    );
    for k in 0..32u32 {
        let p = 1u32 << k;
        let _ = write!(
            laws,
            " (=> (= x (_ bv{p} 32)) (= (bvmul x y) (bvshl y (_ bv{k} 32)))) \
              (=> (= y (_ bv{p} 32)) (= (bvmul x y) (bvshl x (_ bv{k} 32))))"
        );
    }
    format!(
        "(set-logic QF_BV)\n\
         (declare-const x (_ BitVec 32))\n\
         (declare-const y (_ BitVec 32))\n\
         (assert (not (and {laws})))\n\
         (check-sat)\n\
         (reset)\n"
    )
}

/// The ground `mul32` instances of [`universal_mul32_check`] on `pairs`.
fn ground_mul32_instances(pairs: &[(&str, &str)]) -> String {
    let mut out = String::new();
    for (a, b) in pairs {
        let _ = writeln!(
            out,
            "(assert (=> (= {a} (_ bv0 32)) (= (mul32 {a} {b}) (_ bv0 32))))"
        );
        let _ = writeln!(
            out,
            "(assert (=> (= {b} (_ bv0 32)) (= (mul32 {a} {b}) (_ bv0 32))))"
        );
        for k in 0..32u32 {
            let p = 1u32 << k;
            let _ = writeln!(
                out,
                "(assert (=> (= {a} (_ bv{p} 32)) (= (mul32 {a} {b}) (bvshl {b} (_ bv{k} 32)))))"
            );
            let _ = writeln!(
                out,
                "(assert (=> (= {b} (_ bv{p} 32)) (= (mul32 {a} {b}) (bvshl {a} (_ bv{k} 32)))))"
            );
        }
    }
    out
}
