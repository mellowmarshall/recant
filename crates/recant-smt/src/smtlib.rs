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

use std::fmt::Write;

use std::collections::HashMap;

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

impl Sort {
    fn text(self) -> String {
        match self {
            Sort::Bool => "Bool".to_string(),
            Sort::Bv(w) => format!("(_ BitVec {w})"),
            Sort::Mem => "(Array (_ BitVec 32) (_ BitVec 32))".to_string(),
            Sort::Flags => "(Array (_ BitVec 32) Bool)".to_string(),
        }
    }
}

/// An SMT-LIB2 script under construction.
#[derive(Clone, Debug)]
pub struct Script {
    text: String,
    next: usize,
}

impl Default for Script {
    fn default() -> Self {
        Script::new()
    }
}

impl Script {
    /// An empty `QF_BV` script.
    pub fn new() -> Self {
        let mut text = format!("{EXACT_LOGIC}\n");
        for w in MUL_WIDTHS {
            text.push_str(&mul_exact(w));
            text.push('\n');
        }
        Script { text, next: 0 }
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
        let _ = writeln!(self.text, "(declare-const {name} {})", sort.text());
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
        let _ = writeln!(self.text, "(define-fun {name} () {} {term})", sort.text());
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
        if self.text.lines().any(|l| l == decl) {
            return;
        }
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

/// `query` with the products uninterpreted (the module documentation),
/// or `None` when it has no product.
pub fn abstract_products(query: &str) -> Option<String> {
    let divides = query.contains(crate::rmir_div::MARK);
    if !query.contains("(mul") && !query.contains(DMUL_HEAD) && !divides {
        return None;
    }
    let mut q = query
        .replace(EXACT_LOGIC, "(set-logic QF_UFBV)")
        .replace(ARRAY_LOGIC, "(set-logic QF_AUFBV)");
    for w in MUL_WIDTHS {
        q = q.replace(&mul_exact(w), &mul_decl(w));
    }
    if q.contains("(mul128 ") {
        q = q.replace(&mul_exact(128), &mul_decl(128));
    }
    if q.contains(DMUL_HEAD) {
        let lines: Vec<String> = q
            .lines()
            .map(|l| match l.starts_with(DMUL_HEAD) {
                true => "(declare-fun dmul ((_ BitVec 128)) (_ BitVec 128))".to_string(),
                false => l.to_string(),
            })
            .collect();
        q = lines.join("\n") + "\n";
    }
    if divides {
        q = abstract_divisions(&q);
    }
    Some(q)
}

/// `query` with each `bvudiv` and `bvurem` whose operands are not both
/// literals an uninterpreted function of its width (`div_q<w>`,
/// `div_r<w>`), declared after each `set-logic`: only in a query that
/// holds a division chain's effect ([`crate::rmir_div::MARK`]), where the
/// LLVM reading and the effect divide the same words. Every model of the
/// exact query is a model of the abstract one (interpret each function as
/// the division it replaces), so an abstract `unsat` proves the exact
/// claim, as for [`abstract_products`]. A division whose width this
/// reading does not find stays exact, which is sound too.
fn abstract_divisions(query: &str) -> String {
    let widths: HashMap<&str, u32> = query.lines().filter_map(declared).collect();
    let mut out = String::with_capacity(query.len());
    let mut used = std::collections::BTreeSet::new();
    let mut rest = query;
    while let Some(at) = ["(bvudiv ", "(bvurem "]
        .iter()
        .filter_map(|h| rest.find(h).map(|k| (k, *h)))
        .min()
    {
        let (k, head) = at;
        out.push_str(&rest[..k]);
        rest = &rest[k + head.len()..];
        let ops = operands(rest);
        let w = match ops.as_slice() {
            [a, b] if !(a.starts_with("(_ bv") && b.starts_with("(_ bv")) => {
                width(a, &widths).or_else(|| width(b, &widths))
            }
            _ => None,
        };
        match w {
            Some(w) => {
                let f = if head == "(bvudiv " { "q" } else { "r" };
                out.push_str(&format!("(div_{f}{w} "));
                used.insert((f, w));
            }
            None => out.push_str(head),
        }
    }
    out.push_str(rest);
    let decls: String = used
        .iter()
        .map(|(f, w)| {
            format!("\n(declare-fun div_{f}{w} ((_ BitVec {w}) (_ BitVec {w})) (_ BitVec {w}))")
        })
        .collect();
    let mut q = String::with_capacity(out.len() + decls.len());
    for line in out.split_inclusive('\n') {
        match line.starts_with("(set-logic ") {
            true => q.push_str(&format!("{}{decls}\n", line.trim_end())),
            false => q.push_str(line),
        }
    }
    q
}

/// The name and bit-vector width a declaration or a definition of a
/// constant in `line` gives.
fn declared(line: &str) -> Option<(&str, u32)> {
    let rest = ["(declare-const ", "(declare-fun ", "(define-fun "]
        .iter()
        .find_map(|h| line.strip_prefix(h))?;
    let (name, rest) = rest.split_once(' ')?;
    let rest = rest.strip_prefix("() ").unwrap_or(rest);
    let w = rest
        .strip_prefix("(_ BitVec ")?
        .split(')')
        .next()?
        .parse()
        .ok()?;
    Some((name, w))
}

/// The first two terms of `text` (the operands of a list whose head was
/// read), each one atom or one balanced list.
fn operands(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = text.trim_start();
    while out.len() < 2 && !rest.starts_with(')') && !rest.is_empty() {
        let end = term_end(rest);
        out.push(&rest[..end]);
        rest = rest[end..].trim_start();
    }
    out
}

/// The length of the term `text` starts with.
fn term_end(text: &str) -> usize {
    if !text.starts_with('(') {
        return text.find([' ', ')', '\n']).unwrap_or(text.len());
    }
    let mut depth = 0usize;
    for (i, c) in text.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return i + 1;
                }
            }
            _ => {}
        }
    }
    text.len()
}

/// The bit-vector width of the term `t`, where this reading finds it: a
/// literal, a declared name, an `extract` or an extension, or an
/// operation whose first operand's width is the result's.
fn width(t: &str, widths: &HashMap<&str, u32>) -> Option<u32> {
    if let Some(r) = t.strip_prefix("(_ bv") {
        return r.split_once(' ')?.1.strip_suffix(')')?.parse().ok();
    }
    if !t.starts_with('(') {
        return widths.get(t).copied();
    }
    let inner = &t[1..t.len() - 1];
    if let Some(r) = inner.strip_prefix("(_ extract ") {
        let (hi, r) = r.split_once(' ')?;
        let lo = r.split(')').next()?;
        return Some(hi.parse::<u32>().ok()? - lo.parse::<u32>().ok()? + 1);
    }
    for ext in ["(_ zero_extend ", "(_ sign_extend "] {
        if let Some(r) = inner.strip_prefix(ext) {
            let (k, r) = r.split_once(')')?;
            let x = operands(r);
            return Some(k.parse::<u32>().ok()? + width(x.first()?, widths)?);
        }
    }
    let head = term_end(inner);
    let ops = operands(&inner[head..]);
    match &inner[..head] {
        "ite" => width(ops.get(1)?, widths),
        "bvadd" | "bvsub" | "bvmul" | "bvand" | "bvor" | "bvxor" | "bvnot" | "bvneg" | "bvshl"
        | "bvlshr" | "bvashr" | "bvudiv" | "bvurem" => width(ops.first()?, widths),
        _ => None,
    }
}

/// The start of the definition of `dmul`, the product by a constant of a
/// 128-bit word ([`dmul_exact`]).
const DMUL_HEAD: &str = "(define-fun dmul ((x (_ BitVec 128))) (_ BitVec 128) ";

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
