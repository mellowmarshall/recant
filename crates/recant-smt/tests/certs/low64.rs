//! Low-word `i64` values (#488, `recant_smt::llvm_low64`) on the checker's
//! own reading of the real program `quant::rounding_divide_by_pot` (the
//! kernels fixture's copy of the workload's source): its two 64-bit values
//! read as low words, the `lift`, `lift-sim` and `lift-struct` certificates
//! built (and, with Z3, proved), and the near misses, each refused or
//! refuted by name: rustc's IR with one line changed (the lifter's twins
//! are in recant-lift's `tests/low64.rs`), the lifted program without the
//! 64-bit `shl`'s mask or with the shifted constant changed, and the
//! 32-bit shift steps for the 64-bit `shl`.

use crate::support::{ir, prove, z3};
use recant_lift::Lifted;
use recant_lift::llvm::Bin;
use recant_smt::cert::Outcome;
use recant_smt::cert_lift::{self, Io};
use recant_smt::lift_rules::{Template, matched};
use recant_smt::llvm_ir::{self, Func, Kind};
use recant_smt::llvm_low64::{Fact, REFUSED};
use recant_smt::{lift_rules64, lift_struct, sim_lift};
use recant_syntax::ast::{BinOp, Expr, ExprKind, Stmt, StmtKind};
use std::path::Path;

const PATH: &str = "kernels::quant::rounding_divide_by_pot";

fn sym(ir: &str, path: &str) -> String {
    llvm_ir::defines(ir)
        .into_iter()
        .find(|s| crate::support::demangled(s) == path)
        .unwrap_or_else(|| panic!("no {path}"))
}

fn both() -> (Func, Lifted) {
    let s = sym(ir::ir_host(), PATH);
    let f = llvm_ir::read(ir::ir_host(), &s).unwrap_or_else(|e| panic!("{e}"));
    let l = recant_lift::lift(ir::ir_host(), &s).unwrap_or_else(|e| panic!("{e}"));
    (f, l)
}

/// `text` with `old` changed to `new` in the one line of the function
/// whose `define` line holds `at` (rustc's IR, one line changed).
fn edited(text: &str, at: &str, old: &str, new: &str) -> String {
    let (mut inside, mut hits, mut out) = (false, 0, String::new());
    for line in text.lines() {
        inside = if line.starts_with("define ") {
            line.contains(at)
        } else {
            inside
        };
        let hit = inside && line.contains(old);
        hits += usize::from(hit);
        out.push_str(&if hit {
            line.replace(old, new)
        } else {
            line.to_string()
        });
        out.push('\n');
    }
    assert_eq!(hits, 1, "`{old}`");
    out
}

/// `l` with `change` on each expression of its `main` (both halves).
fn changed(l: &Lifted, change: &dyn Fn(&mut Expr) -> bool) -> Lifted {
    fn walk(e: &mut Expr, change: &dyn Fn(&mut Expr) -> bool, n: &mut usize) {
        if change(e) {
            *n += 1;
            return;
        }
        match &mut e.kind {
            ExprKind::Bin(_, a, b) => {
                walk(a, change, n);
                walk(b, change, n);
            }
            ExprKind::Shift(_, a, _) | ExprKind::Not(a) => walk(a, change, n),
            _ => {}
        }
    }
    let mut l = l.clone();
    let mut n = 0;
    for p in l.program.procs.iter_mut().filter(|p| p.name.text == "main") {
        for s in &mut p.body {
            if let Stmt {
                kind: StmtKind::Update { e, .. },
                ..
            } = s
            {
                walk(e, change, &mut n);
            }
        }
    }
    assert_eq!(n, 2, "the shift's step and its undo");
    l.module = recant_mir::lower::lower(&l.program).expect("lowers");
    l
}

fn mask_dropped(e: &mut Expr) -> bool {
    let ExprKind::Bin(BinOp::Mul, a, b) = &e.kind else {
        return false;
    };
    if !matches!(&b.kind, ExprKind::Bin(BinOp::Lt, _, k) if matches!(k.kind, ExprKind::Lit(32))) {
        return false;
    }
    let a = (**a).clone();
    *e = a;
    true
}

fn constant_changed(e: &mut Expr) -> bool {
    match &mut e.kind {
        ExprKind::Bin(BinOp::Mul, a, _) if matches!(a.kind, ExprKind::Lit(u32::MAX)) => {
            a.kind = ExprKind::Lit(u32::MAX - 1);
            true
        }
        _ => false,
    }
}

/// The checker reads the real program's two 64-bit values (`zext` and
/// `shl`) as low words and builds every lift certificate; the lifted
/// program without the 64-bit `shl`'s mask is refused by the structural
/// check (no solver).
#[test]
fn the_checker_reads_low_word_values_and_builds_the_certificates() {
    let (f, l) = both();
    let facts = recant_smt::llvm_slice::bounds(&f).expect("facts");
    assert_eq!(facts.len(), 2, "{facts:?}");
    assert!(facts.values().all(|x| *x == Fact::Low));
    let c = l.checked().expect("checked");
    cert_lift::lift(&f, &c, &Io::of(&l), PATH).expect("lift");
    sim_lift::lift(&f, &l, PATH).expect("lift-sim");
    let st = lift_struct::check(&f, &l).expect("lift-struct");
    assert_eq!(st.lemmas.len(), 13, "the lemmas");
    for rule in ["zext", "shl", "trunc"] {
        assert!(
            st.lemmas
                .iter()
                .any(|c| c.name == format!("lift-rule {rule}")
                    && c.query.contains("lift-rule lemma (64-bit)")),
            "{rule}"
        );
    }
    let e = lift_struct::check(&f, &changed(&l, &mask_dropped)).expect_err("refused");
    assert!(e.contains("not its rule shl's instance"), "{e}");
}

/// The near misses on the checker's reading, rustc's IR with one line
/// changed: each keeps the first reading's refusal, and the low-word
/// form's reason follows (this reader reads a 64-bit `lshr` and `ashr`,
/// which the lifter refuses as it reads them; an `add` of the `zext i32`
/// count is a two-word value since #1229, which both readers read). A 64-bit value read by a 32-bit `xor`
/// is IR that LLVM rejects: since #566 the gate's name table refuses it
/// first (the low-word form's own rule, a value read outside `shl i64` or
/// `trunc`, stays behind it as that reading's condition).
#[test]
fn near_misses_of_the_low_word_form_are_refused_by_the_checker() {
    let ir = ir::ir_host();
    let s = sym(ir, PATH);
    let at = "rounding_divide_by_pot";
    let shl = "%notmask = shl nsw i64 -1, %1";
    for (old, new, why) in [
        (
            shl,
            "%notmask = lshr i64 -1, %1",
            "64-bit instruction `%notmask`",
        ),
        (
            shl,
            "%notmask = ashr i64 -1, %1",
            "64-bit instruction `%notmask`",
        ),
    ] {
        let e = llvm_ir::read(&edited(ir, at, old, new), &s).expect_err(new);
        assert!(e.contains("i64"), "{new}: {e}");
        assert!(
            e.contains(&format!("{REFUSED}{why}")),
            "{why:?} not in {e:?}"
        );
    }
    let add = edited(ir, at, shl, "%notmask = add i64 -1, %1");
    assert!(
        recant_smt::llvm_two64::read(&add, &s).is_ok(),
        "a two-word `add`"
    );
    let xor = edited(
        ir,
        at,
        "%mask = xor i32 %2, -1",
        "%mask = xor i32 %notmask, -1",
    );
    let e = llvm_ir::read(&xor, &s).expect_err("a 64-bit value read by an `i32` `xor`");
    assert!(e.contains("a local name used at another type than its definition's: `%notmask` is `i64`, used as `i32`"), "{e}");
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../recant-lift-suite/src/lib.rs");
    let suite = ir::compile_crate_host(root.to_str().expect("utf8"), "suite", 0);
    let div = sym(&suite, "suite::arith::fix16_div");
    // a shift by 33, which no two-word group takes (#1229: by 1, the
    // two-word reading takes the loop)
    let low = "%w3 = zext i32 %bit.sroa.0.031 to i64\n  %s3 = shl i64 %w3, 33\n  %3 = trunc i64 %s3 to i32";
    let looped = edited(&suite, "fix16_div", "%3 = shl i32 %bit.sroa.0.031, 1", low);
    let e = llvm_ir::read(&looped, &div).expect_err("a loop");
    assert!(
        e.contains("a loop in a function with a 64-bit value"),
        "{e}"
    );
    assert!(llvm_ir::read(&suite, &div).is_ok());
}

/// The near misses that reach the phi and parameter checks on the
/// checker's reading, each refused by name: a 64-bit phi, a 64-bit value
/// into an `i32` phi (IR that LLVM rejects: since #566 the gate's name
/// table refuses it first), an `i64` parameter as the shift amount (the
/// lifter refuses that one as it reads the signature), and a `zext` named
/// `%""`.
#[test]
fn near_misses_of_the_phi_and_parameter_checks_are_refused_by_the_checker() {
    let ir = ir::ir_host();
    let s = sym(ir, PATH);
    let wants = [
        format!("{REFUSED}64-bit phi `%notmask`"),
        "a local name used at another type than its definition's: `%notmask` is `i64`, used as `i32`".to_string(),
        format!("{REFUSED}64-bit parameter `%n`"),
    ];
    for ((what, text), want) in crate::support::low64_ir::phi_and_param(ir)
        .into_iter()
        .zip(wants)
    {
        let e = llvm_ir::read(&text, &s).expect_err(what);
        assert!(e.contains(&want), "{what}: {want:?} not in {e:?}");
    }
    // `%""` is no name of the alphabet: the gate refuses it by name (#509)
    let e = llvm_ir::read(&crate::support::low64_ir::unnamed(ir), &s).expect_err("unnamed");
    assert!(e.contains("a `%` with no name"), "{e}");
}

/// With Z3: `lift`, `lift-sim` and every `lift-struct` lemma prove; the
/// lifted program with the shifted constant `-1` changed is refuted by
/// `lift`; and the 64-bit `shl`'s lemma with the 32-bit steps (whose word
/// is `a << (n - 32)` from 32 to 63, not 0) is refuted.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn rounding_divide_by_pot_is_certified_and_its_near_misses_refuted() {
    let z3 = z3();
    let (f, l) = both();
    let c = l.checked().expect("checked");
    let proved = |q: &recant_smt::cert::Certificate| {
        assert_eq!(
            prove(&z3, q).expect("z3").outcome,
            Outcome::Proved,
            "{}",
            q.name
        );
    };
    proved(&cert_lift::lift(&f, &c, &Io::of(&l), PATH).expect("lift"));
    proved(&sim_lift::lift(&f, &l, PATH).expect("lift-sim"));
    let st = lift_struct::check(&f, &l).expect("lift-struct");
    st.lemmas.iter().for_each(proved);
    let bad = changed(&l, &constant_changed);
    let bc = bad.checked().expect("checked");
    let q = cert_lift::lift(&f, &bc, &Io::of(&bad), PATH).expect("built");
    let v = prove(&z3, &q).expect("z3").outcome;
    assert!(
        matches!(v, Outcome::Refuted(_)),
        "the changed constant: {v:?}"
    );
    let facts = recant_smt::llvm_slice::bounds(&f).expect("facts");
    let shl = f
        .blocks
        .iter()
        .flat_map(|b| &b.insts)
        .find(|i| matches!(&i.kind, Kind::Bin { op, .. } if op == "shl"))
        .expect("the shl");
    let mut m = matched(shl).expect("the shl rule");
    let xs = recant_smt::lift_rules::placeholders(&m.args);
    m.template = Template::Shift(recant_smt::lift_shift::template(
        Bin::Shl,
        32,
        &xs[0],
        &xs[1],
    ));
    for q in lift_rules64::lemmas_64(shl, &m, &facts).expect("built") {
        let v = prove(&z3, &q).expect("z3").outcome;
        assert!(matches!(v, Outcome::Refuted(_)), "the 32-bit steps: {v:?}");
    }
}
