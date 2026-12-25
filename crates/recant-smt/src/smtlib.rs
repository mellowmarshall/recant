//! SMT-LIB2 text: a [`Script`] of declarations, definitions and
//! assertions in the logic `QF_BV` (`QF_ABV` with a data memory), and the
//! bit-vector terms the encoders build. A term is its SMT-LIB2 text;
//! every definition gets a fresh name, so a query grows linearly with the
//! program however often a value is read.
//!
//! **Products.** Every multiplication is `(mulW a b)`, a function each
//! script defines as `bvmul` ([`MUL_WIDTHS`]). [`abstract_products`]
//! turns the definitions into declarations of uninterpreted functions
//! (`QF_UFBV`): the solver then knows of a product only that equal
//! operands give equal products. Every model of the exact query is a model
//! of the abstract one, so an `unsat` of the abstract query proves the
//! exact claim; it spares the solver the multiplier circuits when both
//! sides of a claim multiply the same words.

use std::collections::HashSet;
use std::fmt::{self, Write};

#[path = "smtlib_div.rs"]
mod div;

/// A sort of the logic.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    /// `Bool`.
    Bool,
    /// `(_ BitVec w)`.
    Bv(u32),
    /// A data memory: `(Array (_ BitVec 32) (_ BitVec 32))`, word `i` at
    /// index `i`. A script that uses it is in `QF_ABV` ([`Script`]).
    Mem,
    /// A flag for each word of a data memory: `(Array (_ BitVec 32)
    /// Bool)` (the poison of each word, `crate::llvm_store`). `QF_ABV`
    /// too.
    Flags,
}

impl fmt::Display for Sort {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Sort::Bool => f.write_str("Bool"),
            Sort::Bv(w) => write!(f, "(_ BitVec {w})"),
            Sort::Mem => f.write_str("(Array (_ BitVec 32) (_ BitVec 32))"),
            Sort::Flags => f.write_str("(Array (_ BitVec 32) Bool)"),
        }
    }
}

/// An SMT-LIB2 script under construction.
#[derive(Clone, Debug)]
pub struct Script {
    text: String,
    next: usize,
    declared_funs: HashSet<String>,
}

impl Default for Script {
    fn default() -> Self {
        Script::new()
    }
}

impl Script {
    /// An empty `QF_BV` script.
    pub fn new() -> Self {
        let mut text = String::with_capacity(512);
        text.push_str(EXACT_LOGIC);
        text.push('\n');
        for (exact, _) in MUL_REWRITES {
            text.push_str(exact);
            text.push('\n');
        }
        Script {
            text,
            next: 0,
            declared_funs: HashSet::new(),
        }
    }

    /// A `;` comment line (newlines in `c` become separate comment lines).
    pub fn comment(&mut self, c: &str) {
        for line in c.lines() {
            let _ = writeln!(self.text, "; {line}");
        }
    }

    /// Declare the constant `name` of sort `sort`; gives `name`.
    pub fn declare(&mut self, name: &str, sort: Sort) -> String {
        self.arrays(sort);
        let _ = writeln!(self.text, "(declare-const {name} {sort})");
        name.to_string()
    }

    /// Declare a fresh constant `<prefix><n>` of sort `sort`; gives its name.
    pub(crate) fn fresh(&mut self, prefix: &str, sort: Sort) -> String {
        let name = format!("{prefix}{}", self.next);
        self.next += 1;
        self.declare(&name, sort)
    }

    /// Define a fresh constant `<prefix><n>` equal to `term`; gives its
    /// name.
    pub fn define(&mut self, prefix: &str, sort: Sort, term: &str) -> String {
        self.arrays(sort);
        let name = format!("{prefix}{}", self.next);
        self.next += 1;
        let _ = writeln!(self.text, "(define-fun {name} () {sort} {term})");
        name
    }

    /// A script that uses a data memory is in `QF_ABV`: its logic line is
    /// changed the first time a [`Sort::Mem`] or [`Sort::Flags`] is
    /// declared or defined.
    fn arrays(&mut self, sort: Sort) {
        if matches!(sort, Sort::Mem | Sort::Flags) && self.text.starts_with(EXACT_LOGIC) {
            self.text.replace_range(..EXACT_LOGIC.len(), ARRAY_LOGIC);
        }
        let uf = UF_LOGICS[0].1;
        if matches!(sort, Sort::Mem | Sort::Flags) && self.text.starts_with(uf) {
            self.text.replace_range(..uf.len(), UF_LOGICS[1].1);
        }
    }

    /// Declare an uninterpreted function, `decl` its whole
    /// `(declare-fun ...)` command, once (a second declaration is
    /// dropped): the logic line gains uninterpreted functions.
    pub fn declare_fun(&mut self, decl: &str) {
        if self.declared_funs.contains(decl) {
            return;
        }
        self.declared_funs.insert(decl.to_string());
        for (from, to) in UF_LOGICS {
            if self.text.starts_with(from) {
                self.text.replace_range(..from.len(), to);
            }
        }
        let _ = writeln!(self.text, "{decl}");
    }

    /// Assert `term`.
    pub fn assert(&mut self, term: &str) {
        let _ = writeln!(self.text, "(assert {term})");
    }

    /// Assert `term` under the name `name`, so the query says what it is.
    pub fn assert_named(&mut self, name: &str, term: &str) {
        let _ = writeln!(self.text, "(assert (! {term} :named {name}))");
    }

    /// Append raw SMT-LIB2 commands.
    pub fn raw(&mut self, commands: &str) {
        if commands.contains("(declare-fun ") {
            for line in commands.lines() {
                if line.starts_with("(declare-fun ") && !self.declared_funs.contains(line) {
                    self.declared_funs.insert(line.to_string());
                }
            }
        }
        self.text.push_str(commands);
        if !commands.ends_with('\n') {
            self.text.push('\n');
        }
    }

    /// The script so far.
    pub fn text(&self) -> &str {
        &self.text
    }
}

/// A script's bytes are charged when it is dropped (recant-meter,
/// scripts/ship/tiers.md): its whole text, once.
impl Drop for Script {
    fn drop(&mut self) {
        recant_meter::charge(recant_meter::Unit::Query, self.text.len() as u64);
    }
}

/// The largest query text any encoder builds, in bytes: an encoding that
/// grows past it stops with a "too long" refusal, and a query past it is
/// never run ([`crate::cert::prove`] gives it as undecided). It keeps a
/// certificate test's memory bounded (the encoders' own tables grow with
/// the text): a program too big for a whole-run form is refused, not
/// encoded until the machine runs out of memory.
pub const MAX_QUERY_BYTES: usize = 128 << 20;

/// The logic line of an exact query.
const EXACT_LOGIC: &str = "(set-logic QF_BV)";

/// The logic line of an exact query with a data memory.
const ARRAY_LOGIC: &str = "(set-logic QF_ABV)";

/// The logic lines of a query with uninterpreted functions
/// ([`Script::declare_fun`]), without and with a data memory.
const UF_LOGICS: [(&str, &str); 2] = [
    (EXACT_LOGIC, "(set-logic QF_UFBV)"),
    (ARRAY_LOGIC, "(set-logic QF_AUFBV)"),
];

/// The widths of the product functions every script defines.
pub const MUL_WIDTHS: [u32; 6] = [1, 2, 8, 16, 32, 64];

const MUL_REWRITES: [(&str, &str); 6] = [
    (
        "(define-fun mul1 ((a (_ BitVec 1)) (b (_ BitVec 1))) (_ BitVec 1) (bvmul a b))",
        "(declare-fun mul1 ((_ BitVec 1) (_ BitVec 1)) (_ BitVec 1))",
    ),
    (
        "(define-fun mul2 ((a (_ BitVec 2)) (b (_ BitVec 2))) (_ BitVec 2) (bvmul a b))",
        "(declare-fun mul2 ((_ BitVec 2) (_ BitVec 2)) (_ BitVec 2))",
    ),
    (
        "(define-fun mul8 ((a (_ BitVec 8)) (b (_ BitVec 8))) (_ BitVec 8) (bvmul a b))",
        "(declare-fun mul8 ((_ BitVec 8) (_ BitVec 8)) (_ BitVec 8))",
    ),
    (
        "(define-fun mul16 ((a (_ BitVec 16)) (b (_ BitVec 16))) (_ BitVec 16) (bvmul a b))",
        "(declare-fun mul16 ((_ BitVec 16) (_ BitVec 16)) (_ BitVec 16))",
    ),
    (
        "(define-fun mul32 ((a (_ BitVec 32)) (b (_ BitVec 32))) (_ BitVec 32) (bvmul a b))",
        "(declare-fun mul32 ((_ BitVec 32) (_ BitVec 32)) (_ BitVec 32))",
    ),
    (
        "(define-fun mul64 ((a (_ BitVec 64)) (b (_ BitVec 64))) (_ BitVec 64) (bvmul a b))",
        "(declare-fun mul64 ((_ BitVec 64) (_ BitVec 64)) (_ BitVec 64))",
    ),
];

const MUL128_REWRITE: (&str, &str) = (
    "(define-fun mul128 ((a (_ BitVec 128)) (b (_ BitVec 128))) (_ BitVec 128) (bvmul a b))",
    "(declare-fun mul128 ((_ BitVec 128) (_ BitVec 128)) (_ BitVec 128))",
);

/// The product function of width `w` defined as `bvmul`.
pub(crate) fn mul_exact(w: u32) -> String {
    format!(
        "(define-fun mul{w} ((a (_ BitVec {w})) (b (_ BitVec {w}))) (_ BitVec {w}) (bvmul a b))"
    )
}

/// The uninterpreted product function declaration of width `w`.
pub(crate) fn mul_decl(w: u32) -> String {
    format!("(declare-fun mul{w} ((_ BitVec {w}) (_ BitVec {w})) (_ BitVec {w}))")
}

/// The product of two `w`-bit terms (`w` one of [`MUL_WIDTHS`]).
pub fn mul(w: u32, a: &str, b: &str) -> String {
    debug_assert!(MUL_WIDTHS.contains(&w), "a product of width {w}");
    format!("(mul{w} {a} {b})")
}

fn exact_mul_rewrite(
    line: &str,
    query: &str,
    has_mul128: &mut Option<bool>,
) -> Option<&'static str> {
    if !line.starts_with("(define-fun mul") {
        return None;
    }
    for (from, to) in MUL_REWRITES {
        if from == line {
            return Some(to);
        }
    }
    if line == MUL128_REWRITE.0 {
        if *has_mul128.get_or_insert_with(|| query.contains("(mul128 ")) {
            return Some(MUL128_REWRITE.1);
        }
        return Some(MUL128_REWRITE.0);
    }
    None
}

fn rewrite_inline(line: &str, query: &str, has_mul128: &mut Option<bool>) -> String {
    let mut s = line.to_string();
    if s.contains(EXACT_LOGIC) {
        s = s.replace(EXACT_LOGIC, "(set-logic QF_UFBV)");
    }
    if s.contains(ARRAY_LOGIC) {
        s = s.replace(ARRAY_LOGIC, "(set-logic QF_AUFBV)");
    }
    if s.contains("(define-fun mul") {
        for (from, to) in MUL_REWRITES {
            if s.contains(from) {
                s = s.replace(from, to);
            }
        }
        if s.contains(MUL128_REWRITE.0)
            && *has_mul128.get_or_insert_with(|| query.contains("(mul128 "))
        {
            s = s.replace(MUL128_REWRITE.0, MUL128_REWRITE.1);
        }
    }
    s
}

/// `query` with the products uninterpreted (the module documentation),
/// or `None` when it has no product.
pub fn abstract_products(query: &str) -> Option<String> {
    let divides = query.contains(crate::rmir_div::MARK);
    let has_dmul = query.contains(DMUL_HEAD);
    if !query.contains("(mul") && !has_dmul && !divides {
        return None;
    }
    let mut has_mul128 = None;
    let mut q = String::with_capacity(query.len() + 16);
    for raw_line in query.split_inclusive('\n') {
        let (line, nl) = match raw_line.strip_suffix('\n') {
            Some(l) => match l.strip_suffix('\r') {
                Some(l) => (l, if has_dmul { "\n" } else { "\r\n" }),
                None => (l, "\n"),
            },
            None => (raw_line, if has_dmul { "\n" } else { "" }),
        };
        if line == EXACT_LOGIC {
            q.push_str("(set-logic QF_UFBV)");
            q.push_str(nl);
        } else if line == ARRAY_LOGIC {
            q.push_str("(set-logic QF_AUFBV)");
            q.push_str(nl);
        } else if has_dmul && line.starts_with(DMUL_HEAD) {
            q.push_str(DMUL_DECL);
            q.push_str(nl);
        } else if let Some(mapped) = exact_mul_rewrite(line, query, &mut has_mul128) {
            q.push_str(mapped);
            q.push_str(nl);
        } else if line.contains("(set-logic QF_") || line.contains("(define-fun mul") {
            q.push_str(&rewrite_inline(line, query, &mut has_mul128));
            q.push_str(nl);
        } else if !has_dmul {
            q.push_str(raw_line);
        } else {
            q.push_str(line);
            q.push_str(nl);
        }
    }
    if divides {
        q = div::abstract_divisions(&q);
    }
    Some(q)
}

/// The start of the definition of `dmul`, the product by a constant of a
/// 128-bit word ([`dmul_exact`]).
const DMUL_HEAD: &str = "(define-fun dmul ((x (_ BitVec 128))) (_ BitVec 128) ";

const DMUL_DECL: &str = "(declare-fun dmul ((_ BitVec 128)) (_ BitVec 128))";

/// The definition of `(dmul x)`, `x * d` at 128 bits (#498, the 64-bit
/// division's plan, `crate::lift_two64_div`): [`abstract_products`] makes
/// it uninterpreted, as it does the product functions.
pub fn dmul_exact(d: u64) -> String {
    format!("{DMUL_HEAD}(bvmul x (_ bv{d} 128)))")
}

/// `query` with constant-table equality premises (`:named pre_table_<k>`)
/// weakened to `true`, or `None` when it has none. Sound when the exact
/// premises are also checked `sat`: every model of `pre_table_<k>` satisfies
/// `true`, so `unsat` under the weakened premise proves `unsat` under
/// `pre_table_<k>` without case-splitting on 256-entry table constants.
pub fn abstract_tables(query: &str) -> Option<String> {
    if !query.contains(" :named pre_table_") {
        return None;
    }
    let mut changed = false;
    let mut out = String::with_capacity(query.len());
    for line in query.lines() {
        if let Some((_, rest)) = line.split_once(" :named pre_table_")
            && line.starts_with("(assert (! ")
        {
            changed = true;
            out.push_str("(assert (! true :named pre_table_");
            out.push_str(rest);
            out.push('\n');
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    changed.then_some(out)
}

/// The `w`-bit literal of the low `w` bits of `v`.
pub fn lit(w: u32, v: u64) -> String {
    let v = if w >= 64 { v } else { v & ((1u64 << w) - 1) };
    format!("(_ bv{v} {w})")
}

/// `(op a b ...)`.
pub fn app(op: &str, args: &[&str]) -> String {
    let mut s = format!("({op}");
    for a in args {
        s.push(' ');
        s.push_str(a);
    }
    s.push(')');
    s
}

/// `(ite c a b)`.
pub fn ite(c: &str, a: &str, b: &str) -> String {
    app("ite", &[c, a, b])
}

/// The conjunction of `ts` (`true` when empty).
pub fn and(ts: &[String]) -> String {
    match ts {
        [] => "true".to_string(),
        [t] => t.clone(),
        _ => app("and", &ts.iter().map(String::as_str).collect::<Vec<_>>()),
    }
}

/// The disjunction of `ts` (`false` when empty).
pub fn or(ts: &[String]) -> String {
    match ts {
        [] => "false".to_string(),
        [t] => t.clone(),
        _ => app("or", &ts.iter().map(String::as_str).collect::<Vec<_>>()),
    }
}

/// `(not t)`.
pub fn not(t: &str) -> String {
    app("not", &[t])
}

/// `(= a b)`.
pub fn eq(a: &str, b: &str) -> String {
    app("=", &[a, b])
}

/// `a` widened by `k` zero bits.
pub fn zext(k: u32, a: &str) -> String {
    match k {
        0 => a.to_string(),
        _ => format!("((_ zero_extend {k}) {a})"),
    }
}

/// `a` widened by `k` copies of its sign bit.
pub fn sext(k: u32, a: &str) -> String {
    match k {
        0 => a.to_string(),
        _ => format!("((_ sign_extend {k}) {a})"),
    }
}

/// Bits `hi` down to `lo` of `a`.
pub fn extract(hi: u32, lo: u32, a: &str) -> String {
    format!("((_ extract {hi} {lo}) {a})")
}

#[cfg(test)]
#[path = "smtlib_tests.rs"]
mod tests;
