//! Production `recant_workloads::harmonic::{power, exceeds, Detection::flags}`
//! (#1229) on RV32IM LLVM IR: the whole `recant-workloads` library
//! (`key_gen_ir::ir`, `opt-level=1`, `debuginfo=0`) and standalone
//! `harmonic.rs` + `fft.rs` with the production `fft_table.rs`
//! (`pid_fft_ir::compile_modules`, `debuginfo=0` and `debuginfo=2`); the
//! near misses both readers refuse by name and the semantic IR mutants, each
//! an edit of the whole library cut to the edited function
//! (`key_gen_ir::slice`). Every line is found by its shape, never by a
//! compiler-chosen SSA name. Shared between `recant-lift/tests/lift/harmonic.rs`
//! and `recant-smt/tests/certs/harmonic.rs`.

use crate::key_gen_ir;
use crate::pid_fft_ir;

/// Standalone `harmonic.rs` + `fft.rs` at `debuginfo=0`, once per test binary.
pub fn standalone_dbg0(manifest: &str, tmp: &str) -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| pid_fft_ir::compile_modules(manifest, tmp, 0, &["fft", "harmonic"]))
}

/// Standalone `harmonic.rs` + `fft.rs` at `debuginfo=2`, once per test binary.
pub fn standalone_dbg2(manifest: &str, tmp: &str) -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| pid_fft_ir::compile_modules(manifest, tmp, 2, &["fft", "harmonic"]))
}

/// Standalone `debuginfo=2` cut to `sym` (`key_gen_ir::slice`): the whole
/// module holds a `waveform` closure whose `switch` ends `  ], !dbg !N`,
/// which both readers' text gates refuse module-wide by one name
/// ([`DBG2_SWITCH`]); no target reaches that closure.
pub fn dbg2_cut(manifest: &str, tmp: &str, sym: fn(&str) -> String) -> (String, String) {
    let whole = standalone_dbg2(manifest, tmp);
    let s = sym(whole);
    (key_gen_ir::slice(whole, &[&s]), s)
}

/// What both readers' refusals of the whole standalone `debuginfo=2`
/// module name.
pub const DBG2_SWITCH: &str = "unbalanced brackets: `  ], !dbg !";

/// The one `define`d symbol of module `harmonic` in `ir` that ends with `tail`.
fn find(ir: &str, tail: &str) -> String {
    let syms: Vec<&str> = ir
        .lines()
        .filter(|l| l.starts_with("define "))
        .filter_map(|l| l.split_once(" @").and_then(|(_, r)| r.split_once('(')))
        .map(|(s, _)| s)
        .filter(|s| s.contains("8harmonic") && s.ends_with(tail))
        .collect();
    assert_eq!(syms.len(), 1, "one `harmonic` symbol ending `{tail}`");
    syms[0].to_string()
}

/// `harmonic::power`'s symbol in `ir`.
pub fn power(ir: &str) -> String {
    find(ir, "8harmonic5power")
}

/// `harmonic::exceeds`' symbol in `ir`.
pub fn exceeds(ir: &str) -> String {
    find(ir, "8harmonic7exceeds")
}

/// `harmonic::Detection::flags`' symbol in `ir`.
pub fn flags(ir: &str) -> String {
    find(ir, "9Detection5flags")
}

/// The name `%v` an assignment line defines (without the `%`).
fn lhs(line: &str) -> &str {
    let (l, _) = line.trim().split_once(" = ").expect("an assignment");
    l.trim_start_matches('%')
}

/// The one line of function `sym` in `ir` holding `needle`.
fn line<'a>(ir: &'a str, sym: &str, needle: &str) -> &'a str {
    let lines: Vec<&str> = key_gen_ir::body(ir, sym)
        .lines()
        .filter(|l| l.contains(needle))
        .collect();
    assert_eq!(lines.len(), 1, "one line of `{sym}` holds `{needle}`");
    lines[0]
}

/// `ir` with `from` changed to `to` on the one line of `sym` holding
/// `needle`, cut to what `sym` reaches.
fn edit(ir: &str, sym: &str, needle: &str, (from, to): (&str, &str)) -> String {
    key_gen_ir::edit(ir, sym, needle, |l| {
        assert!(l.contains(from), "`{from}` in `{l}`");
        l.replacen(from, to, 1)
    })
}

/// The pointer parameter of `Detection::flags`: its name (without the `%`).
fn self_param(ir: &str, sym: &str) -> String {
    let def = key_gen_ir::body(ir, sym).lines().next().expect("define");
    let params = def.split_once('(').expect("(").1;
    let last = params
        .split(')')
        .find(|p| p.contains(" %"))
        .expect("a parameter");
    last.rsplit_once(" %").expect("%").1.to_string()
}

/// Which reading names a near miss's refusal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reading {
    /// The whole reading (`recant_lift::lift`, `recant_smt::llvm_ir::read`).
    Whole,
    /// The two-word `i64` reading (`recant_lift::two64::read`,
    /// `recant_smt::llvm_two64::read`); the whole reading refuses the
    /// `i64` type by name first.
    TwoWord,
}

/// A one-line (or one-line-split) edit of the real IR that both readers
/// refuse, each by name.
pub struct NearMiss {
    /// What the edit is.
    pub what: &'static str,
    /// The edited function's symbol.
    pub sym: String,
    /// The edited module, cut to `sym`.
    pub ir: String,
    /// The reading whose refusals hold the names.
    pub reading: Reading,
    /// The construct the lifter's refusal names.
    lifter: String,
    /// The construct the checker's refusal names.
    checker: String,
}

impl NearMiss {
    /// The construct the checker's (`checker`) or the lifter's refusal names.
    pub fn names(&self, checker: bool) -> &str {
        match checker {
            true => &self.checker,
            false => &self.lifter,
        }
    }
}

/// The near misses of `power`, `exceeds` and `Detection::flags` on the real
/// IR `ir`.
pub fn near_misses(ir: &str) -> Vec<NearMiss> {
    let (p, e, f) = (power(ir), exceeds(ir), flags(ir));
    let me = self_param(ir, &f);
    let nm = |what, sym: &str, ir: String, reading, lifter: String, checker: String| NearMiss {
        what,
        sym: sym.to_string(),
        ir,
        reading,
        lifter,
        checker,
    };
    let same = |what, sym: &str, ir: String, reading, names: String| {
        nm(what, sym, ir, reading, names.clone(), names)
    };
    let order = "(a `define` line of no production's order)".to_string();
    let define = key_gen_ir::body(ir, &p).lines().next().expect("define");
    let range = define
        .split_once("range(i32 ")
        .and_then(|(_, r)| r.split_once(')'))
        .map(|(r, _)| format!("range(i32 {r})"))
        .expect("power's return range");
    let cmp = lhs(line(ir, &e, " = icmp ugt i64 ")).to_string();
    let zext = line(ir, &e, " = zext i32 %r.1 to i64");
    let (zv, zarg) = (lhs(zext), zext.split_whitespace().nth(4).expect("operand"));
    let two = |op: &str, v: &str| {
        (
            format!("64-bit `{op}` `%{v}` outside the two-word form"),
            format!("64-bit instruction `%{v}` outside the two-word form"),
        )
    };
    let (zl, zc) = two("zext", zv);
    let (cl, cc) = two("icmp", &cmp);
    let mul = lhs(line(ir, &e, " = mul i64 ")).to_string();
    let i1 = "(a `i1` result)".to_string();
    vec![
        same(
            "power: a return `range` of `i16` on the `i32` result",
            &p,
            edit(ir, &p, "define ", ("range(i32 ", "range(i16 ")),
            Reading::Whole,
            order.clone(),
        ),
        same(
            "power: an empty return `range` (every result poison)",
            &p,
            edit(ir, &p, "define ", (&range, "range(i32 5, 5)")),
            Reading::Whole,
            order,
        ),
        nm(
            "exceeds: `zext i1` to `i64`",
            &e,
            edit(
                ir,
                &e,
                zext,
                (
                    zext.trim(),
                    &format!("%nm.b = trunc i32 {zarg} to i1\n  %{zv} = zext i1 %nm.b to i64"),
                ),
            ),
            Reading::TwoWord,
            zl,
            zc,
        ),
        nm(
            "exceeds: `icmp uge i64`",
            &e,
            edit(ir, &e, " = icmp ugt i64 ", ("icmp ugt", "icmp uge")),
            Reading::TwoWord,
            cl.clone(),
            cc.clone(),
        ),
        nm(
            "exceeds: `icmp ult i64`",
            &e,
            edit(ir, &e, " = icmp ugt i64 ", ("icmp ugt", "icmp ult")),
            Reading::TwoWord,
            cl,
            cc,
        ),
        nm(
            "exceeds: `sdiv i64` by a value for the first product",
            &e,
            edit(ir, &e, " = mul i64 ", ("mul i64", "sdiv i64")),
            Reading::TwoWord,
            format!("64-bit `sdiv` `%{mul}` outside the two-word form"),
            format!("64-bit instruction `%{mul}` outside the two-word form"),
        ),
        nm(
            "exceeds: a `range` on the `i64` parameter",
            &e,
            edit(
                ir,
                &e,
                "define ",
                ("i64 noundef %p,", "i64 noundef range(i64 0, 5) %p,"),
            ),
            Reading::TwoWord,
            "64-bit parameter `i64 noundef range(i64 0, 5) %p` other than `i64 noundef %name`"
                .into(),
            "64-bit parameter `%p` other than `i64 noundef %p`".into(),
        ),
        same(
            "exceeds: a `bool` result without `zeroext`",
            &e,
            edit(ir, &e, "define ", ("noundef zeroext i1 @", "noundef i1 @")),
            Reading::Whole,
            i1.clone(),
        ),
        same(
            "exceeds: a `signext i1` result",
            &e,
            edit(
                ir,
                &e,
                "define ",
                ("noundef zeroext i1 @", "noundef signext i1 @"),
            ),
            Reading::Whole,
            i1,
        ),
        same(
            "exceeds: `ret i8` of the `i1`",
            &e,
            edit(ir, &e, "  ret i1 ", ("ret i1 ", "ret i8 ")),
            Reading::Whole,
            format!("`%{cmp}` is `i1`, used as `i8`"),
        ),
        same(
            "flags: the `i8` load past the 32 bytes",
            &f,
            edit(ir, &f, &format!("ptr %{me}, i32 24"), ("i32 24", "i32 32")),
            Reading::Whole,
            format!("an `i8` access at byte 32 of `%{me}` (32 bytes)"),
        ),
        same(
            "flags: the `i32` load across the end",
            &f,
            edit(ir, &f, &format!("ptr %{me}, i32 20"), ("i32 20", "i32 30")),
            Reading::Whole,
            format!("an `i32` access at byte 30 of `%{me}` (32 bytes)"),
        ),
        same(
            "flags: the `i8` load inside the `i32` field",
            &f,
            edit(ir, &f, &format!("ptr %{me}, i32 24"), ("i32 24", "i32 22")),
            Reading::Whole,
            format!("overlapping accesses at byte 22 (`i8`) and byte 20 (`i32`) of `%{me}`"),
        ),
        same(
            "flags: `dereferenceable(16)`",
            &f,
            edit(
                ir,
                &f,
                "define ",
                ("dereferenceable(32)", "dereferenceable(16)"),
            ),
            Reading::Whole,
            format!("an `i32` access at byte 20 of `%{me}` (16 bytes)"),
        ),
        same(
            "flags: a store through the `readonly` pointer",
            &f,
            edit(
                ir,
                &f,
                " = zext nneg i8 ",
                ("  %", &format!("  store i8 0, ptr %{me}, align 8\n  %")),
            ),
            Reading::Whole,
            format!("a store through `readonly` pointer parameter `%{me}`"),
        ),
    ]
}

/// A semantic IR mutant: the real IR with one line changed, which both
/// readers read and whose lifted program disagrees with native Rust.
pub struct Mutant {
    /// What the edit is.
    pub what: &'static str,
    /// `power`, `exceeds` or `flags`.
    pub fn_name: &'static str,
    /// The edited function's symbol.
    pub sym: String,
    /// The edited module, cut to `sym`.
    pub ir: String,
}

/// The semantic IR mutants of the three functions on the real IR `ir`.
pub fn mutants(ir: &str) -> Vec<Mutant> {
    let (p, e, f) = (power(ir), exceeds(ir), flags(ir));
    let me = self_param(ir, &f);
    let cmp = line(ir, &e, " = icmp ugt i64 ");
    let ops = cmp.split_once(" i64 ").expect("i64").1.trim().to_string();
    let (a, b) = ops.split_once(", ").expect("two operands");
    let m = |what, fn_name, sym: &str, ir: String| Mutant {
        what,
        fn_name,
        sym: sym.to_string(),
        ir,
    };
    vec![
        m(
            "power: `or` for the sum of squares",
            "power",
            &p,
            edit(ir, &p, " = add nuw i32 ", ("add nuw i32", "or i32")),
        ),
        m(
            "power: `zext` of the real part",
            "power",
            &p,
            edit(ir, &p, " = sext i16 %c.0 ", ("sext", "zext")),
        ),
        m(
            "exceeds: the compare's operands swapped",
            "exceeds",
            &e,
            edit(ir, &e, " = icmp ugt i64 ", (&ops, &format!("{b}, {a}"))),
        ),
        m(
            "exceeds: `icmp sgt` for `icmp ugt`",
            "exceeds",
            &e,
            edit(ir, &e, " = icmp ugt i64 ", ("icmp ugt", "icmp sgt")),
        ),
        m(
            "exceeds: `add` for the product num·p1",
            "exceeds",
            &e,
            edit(ir, &e, " = mul nuw i64 ", ("mul nuw", "add nuw")),
        ),
        m(
            "flags: `xor` for `or`",
            "flags",
            &f,
            edit(ir, &f, " = or i32 ", ("or i32", "xor i32")),
        ),
        m(
            "flags: `individual` read at byte 16",
            "flags",
            &f,
            edit(ir, &f, &format!("ptr %{me}, i32 20"), ("i32 20", "i32 16")),
        ),
    ]
}
