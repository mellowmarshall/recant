//! The near misses of `sha256::compress`'s new forms (#722, #507's
//! acceptance criteria), each one line of rustc's RV32IM IR changed: both
//! readers refuse each by name (Tier 1). Tier 3: Z3 refutes the mutants a
//! name cannot catch: a wrong `llvm.bswap.i32` lowering (its `lift-rule`
//! lemma), and the checker reading a wrong word of `%w` (a stored value,
//! or the fill's 0 in place of a store) or of `%h` (reloaded or stored)
//! against the real lift (the whole-run `lift`, on the rounds' loop cut to
//! 2 trips: Z3's refutation of all 64 rounds exhausts its memory).

use crate::sha256_rv32::{both, edit_all, rv32_ir, sym};
use crate::support::{prove, z3};
use recant_lift::ops;
use recant_smt::cert::Outcome;
use recant_smt::cert_lift::{self, Io};
use recant_smt::lift_rules::{self, Template};
use recant_smt::llvm_ir::{self, Kind};
use recant_syntax::ast::{BinOp, Expr, ExprKind, ShiftOp};
use recant_syntax::span::Span;

/// A near miss: what it is, its IR, and the text both refusals hold.
pub(crate) struct NearMiss {
    pub(crate) what: &'static str,
    pub(crate) ir: String,
    pub(crate) want: &'static str,
}

/// Every near miss of `compress` in `ir`.
pub(crate) fn near_misses(ir: &str) -> Vec<NearMiss> {
    let swap = |from: &'static str, to: &'static str| move |l: &str| l.replace(from, to);
    let one = |what, needle: &str, f: &dyn Fn(&str) -> String, want| NearMiss {
        what,
        ir: edit_all(ir, needle, f),
        want,
    };
    let first_bswap =
        "%_0.i30 = tail call noundef i32 @llvm.bswap.i32(i32 %v.sroa.0.0.copyload.i.i)";
    vec![
        one(
            "a byte swap of 16 bits",
            first_bswap,
            &swap("i32 @llvm.bswap.i32(i32 ", "i16 @llvm.bswap.i16(i16 "),
            "llvm.bswap.i16",
        ),
        one(
            "a fill of byte 1",
            "i8 0, i32 256, i1 false",
            &swap("i8 0,", "i8 1,"),
            "a fill of byte 1, not 0",
        ),
        one(
            "a fill of 254 bytes",
            "i8 0, i32 256, i1 false",
            &swap("i32 256,", "i32 254,"),
            "a fill of 254 bytes at byte 0, not whole 32-bit words",
        ),
        one(
            "a fill of 260 bytes",
            "i8 0, i32 256, i1 false",
            &swap("256", "260"),
            "a fill of 260 bytes at byte 0 past its 256 bytes",
        ),
        one(
            "a negative offset before the array",
            "ptr %15, i32 -64",
            &swap("i32 -64", "i32 -68"),
            "a pointer `%16` at a run-time or outside offset",
        ),
        one(
            "a negative offset to a byte not of a word",
            "ptr %15, i32 -64",
            &swap("i32 -64", "i32 -62"),
            "a load at byte 2 of 256",
        ),
        one(
            "a byte stored into the array",
            "store i32 %_0.i30, ptr %w, align 4",
            &swap("store i32 %_0.i30,", "store i8 0,"),
            "`%w` used by `store i8 0,`",
        ),
        one(
            "a lifetime start before the first loop",
            "  br label %bb15",
            &|l: &str| format!("  call void @llvm.lifetime.start.p0(ptr nonnull %w)\n{l}"),
            "a load of byte 0 before a store or a fill sets it",
        ),
        one(
            "a word of `%h` reloaded after its store",
            "%_59.1 = load i32, ptr %24, align 4",
            &swap("ptr %24,", "ptr %h,"),
            "a load of a word after its store",
        ),
        one(
            "the rounds' loop run 65 times",
            "icmp samesign ult i32 %spec.select65102, 64",
            &swap(", 64", ", 65"),
            "a constant trip count above 64",
        ),
        one(
            "the schedule's exit compared with -1",
            "icmp samesign ult i32 %spec.select6378, 64",
            &swap(", 64", ", -1"),
            "`samesign` that the constants violate",
        ),
        one(
            "the schedule's step a `sext`",
            "%_0.i1.i.i37 = zext i1",
            &swap("zext i1", "sext i1"),
            "a control instruction the fold does not evaluate",
        ),
        one(
            "the schedule's counter read after its loop",
            "%state.sroa.6.0.h.sroa_idx = getelementptr inbounds nuw i8, ptr %h, i32 4",
            &swap("i32 4", "i32 %spec.select63"),
            "a control value of the loop read after it: `%spec.select63`",
        ),
        // the fill's byte and length swapped (#991): LLVM wraps `i8 256`
        // to 0 and reads a fill of no bytes; both readers refuse the line
        one(
            "a fill byte of 256 and a fill of no bytes",
            "i8 0, i32 256, i1 false",
            &swap("i8 0, i32 256,", "i8 256, i32 0,"),
            "i8 256, i32 0, i1 false)` (intrinsic `llvm.memset`)",
        ),
    ]
}

/// Both readers refuse every `step`-th near miss (the first and the last
/// too), each by its name.
fn check_near_misses(step: usize) {
    let ir = rv32_ir();
    let s = sym(ir);
    let misses = near_misses(ir);
    assert_eq!(misses.len(), 14);
    let last = misses.len() - 1;
    for (_, nm) in misses
        .into_iter()
        .enumerate()
        .filter(|(i, _)| *i == 0 || *i == last || i % step == 0)
    {
        let checker = llvm_ir::read(&nm.ir, &s).expect_err(nm.what);
        assert!(checker.contains(nm.want), "{}: checker: {checker}", nm.what);
        let lifter = recant_lift::lift(&nm.ir, &s)
            .expect_err(nm.what)
            .to_string();
        assert!(lifter.contains(nm.want), "{}: lifter: {lifter}", nm.what);
    }
}

#[test]
fn near_misses_of_sha256_compress_sample_are_refused_by_both_readers() {
    check_near_misses(6);
}

#[test]
#[ignore = "tier2"]
fn tier2_near_misses_of_sha256_compress_are_refused_by_both_readers() {
    let _budget = recant_meter_budgets::budget!();
    check_near_misses(1);
}

/// `llvm.bswap.i32` with only its outer bytes swapped:
/// `(x0 << 24) | (x0 & 0xff00) | (x0 & 0xff0000) | (x0 >> 24)`.
fn outer_bytes_only() -> Expr {
    let x = || ops::var(&lift_rules::operand(0));
    let shift = |op, k| Expr {
        kind: ExprKind::Shift(op, Box::new(x()), k),
        span: Span::default(),
    };
    [
        ops::bin(BinOp::And, x(), ops::lit(0xff00)),
        ops::bin(BinOp::And, x(), ops::lit(0x00ff_0000)),
        shift(ShiftOp::Right, 24),
    ]
    .into_iter()
    .fold(shift(ShiftOp::Left, 24), |a, b| ops::bin(BinOp::Or, a, b))
}

/// The kind of verdict, without a counterexample's values.
fn refuted(o: &Outcome) -> bool {
    matches!(o, Outcome::Refuted(_))
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn sha256_compress_mutants_are_refuted() {
    let z3 = z3();
    let ir = rv32_ir();
    let s = sym(ir);
    let (f, _) = both(ir);
    // the byte swap's lowering: the real one proves, a wrong one is refuted
    let i = f.blocks[0]
        .insts
        .iter()
        .find(|i| matches!(&i.kind, Kind::Intrinsic(n, _) if n == "bswap"))
        .expect("a byte swap");
    let mut m = lift_rules::matched(i).expect("bswap's rule");
    let real = prove(&z3, &lift_rules::lemma(i, &m).expect("lemma")).expect("z3");
    assert_eq!(real.outcome, Outcome::Proved, "the real bswap lowering");
    m.template = Template::Expr(outer_bytes_only());
    let v = prove(&z3, &lift_rules::lemma(i, &m).expect("lemma")).expect("z3");
    println!(
        "sha256 rv32im: bswap with its outer bytes only: rlimit {} in {:.2}s",
        v.rlimit, v.secs
    );
    assert!(refuted(&v.outcome), "{:?}", v.outcome);
    // the checker reads a wrong word of `%w` or `%h`, and the whole-run
    // `lift` against the real lift is refuted by Z3: on `compress` with its
    // rounds' loop cut to 2 trips (a refutation of all 64 rounds runs Z3
    // out of memory, at 8 GB too), whose own `lift` proves
    let cut = edit_all(ir, "icmp samesign ult i32 %spec.select65102, 64", |l| {
        l.replace(", 64", ", 2")
    });
    let l = recant_lift::lift(&cut, &s).expect("lifts the cut rounds");
    let checked = l.checked().expect("checked");
    let fc = llvm_ir::read(&cut, &s).expect("reads the cut rounds");
    let own = cert_lift::lift(&fc, &checked, &Io::of(&l), "2 rounds").expect("lift");
    let v = prove(&z3, &own).expect("z3");
    println!(
        "sha256 rv32im: 2 rounds: lift rlimit {} in {:.2}s",
        v.rlimit, v.secs
    );
    assert_eq!(v.outcome, Outcome::Proved, "2 rounds");
    let wrong = [
        (
            "w[0] stored without its byte swap",
            edit_all(&cut, "store i32 %_0.i30, ptr %w, align 4", |l| {
                l.replace("%_0.i30,", "%v.sroa.0.0.copyload.i.i,")
            }),
        ),
        (
            "w[0] left as the fill's 0",
            edit_all(&cut, "store i32 %_0.i30, ptr %w, align 4", |_| {
                String::new()
            }),
        ),
        (
            "h[1] reloaded from h[2]",
            edit_all(&cut, "%_59.1 = load i32, ptr %24, align 4", |l| {
                l.replace("ptr %24,", "ptr %state.sroa.9.0.h.sroa_idx,")
            }),
        ),
        (
            "h[1] and h[2] stored swapped",
            edit_all(
                &edit_all(&cut, "store i32 %_0.i28.1, ptr %24", |l| {
                    l.replace("%_0.i28.1,", "%_0.i28.2,")
                }),
                "store i32 %_0.i28.2, ptr %25",
                |l| l.replace("%_0.i28.2,", "%_0.i28.1,"),
            ),
        ),
    ];
    for (what, bad) in wrong {
        let fw = llvm_ir::read(&bad, &s).unwrap_or_else(|e| panic!("{what}: {e}"));
        let c = cert_lift::lift(&fw, &checked, &Io::of(&l), what).expect("lift");
        let v = prove(&z3, &c).expect("z3");
        println!(
            "sha256 rv32im: {what}: lift rlimit {} in {:.2}s",
            v.rlimit, v.secs
        );
        assert!(refuted(&v.outcome), "{what}: {:?}", v.outcome);
    }
}

/// Outer loop whose entry `E` (`bb2`) holds phis fed by the inner loop's
/// exit `X` (`bb8`) and by a value `%v` defined in the inner loop `L`
/// (`bb7`): both folds must rename `E`'s phis (`%v -> %u2.v`, `%bb8 -> %bb2`)
/// alike, and both must refuse a control read in `E`'s phi or a loop value
/// read in a non-phi line of `E`.
#[test]
fn outer_loop_entry_phis_are_renamed_and_checked_by_both_folds() {
    let head = "define dso_local void @outer(ptr %h, i32 %n) {";
    let body = [
        "start:",
        "  %w = alloca [16 x i8], align 4",
        "  %0 = load i32, ptr %h, align 4",
        "  br label %bb2",
        "bb2:",
        "  %acc = phi i32 [ %0, %start ], [ %v, %bb8 ]",
        "  %k = phi i32 [ 0, %start ], [ %k.next, %bb8 ]",
        "  store i32 %acc, ptr %w, align 4",
        "  br label %bb7",
        "bb7:",
        "  %i = phi i32 [ 0, %bb2 ], [ %i.next, %bb7 ]",
        "  %cur = phi i32 [ %acc, %bb2 ], [ %v, %bb7 ]",
        "  %p = getelementptr inbounds nuw [4 x i8], ptr %w, i32 %i",
        "  %v = add i32 %cur, 1",
        "  store i32 %v, ptr %p, align 4",
        "  %i.next = add nuw i32 %i, 1",
        "  %go = icmp ult i32 %i.next, 3",
        "  br i1 %go, label %bb7, label %bb8",
        "bb8:",
        "  %k.next = add nuw i32 %k, 1",
        "  %done = icmp eq i32 %k.next, %n",
        "  br i1 %done, label %ret, label %bb2",
        "ret:",
        "  store i32 %v, ptr %h, align 4",
        "  ret void",
        "}",
    ];
    let numbered = |ls: &[&str]| -> Vec<(usize, String)> {
        (2usize..)
            .zip(ls.iter().map(|s| (*s).to_string()))
            .collect()
    };
    let fold_both = |ls: &[&str]| {
        let lines = numbered(ls);
        let lifter = recant_lift::trip_fold::fold(head, &lines)
            .map_err(|(n, why)| format!("line {n}: {why}"));
        let checker = recant_smt::llvm_trip_fold::fold(head, &lines, false);
        assert_eq!(lifter, checker);
        checker
    };
    let folded = fold_both(&body).expect("folds").expect("inner loop");
    let text: String = folded.iter().map(|(_, l)| format!("{l}\n")).collect();
    assert!(
        text.contains("%acc = phi i32 [ %0, %start ], [ %u2.v, %bb2 ]"),
        "entry phi must read last copy %u2.v from %bb2:\n{text}"
    );
    assert!(
        text.contains("%k = phi i32 [ 0, %start ], [ %k.next, %bb2 ]"),
        "entry counter phi must relabel %bb8 -> %bb2:\n{text}"
    );
    assert!(
        !text.contains("%bb8"),
        "no stale reference to removed exit block %bb8:\n{text}"
    );

    // Near miss 1: entry phi reads inner loop's control value `%i`.
    let mut ctl_phi = body;
    ctl_phi[5] = "  %acc = phi i32 [ %0, %start ], [ %i, %bb8 ]";
    let err = fold_both(&ctl_phi).expect_err("control read in entry phi");
    assert!(
        err.contains("a control value of the loop read after it: `%i`"),
        "{err}"
    );

    // Near miss 2: non-phi line in `E` reads inner loop value `%v`.
    let mut pre_read = body;
    pre_read[7] = "  store i32 %v, ptr %w, align 4";
    let err = fold_both(&pre_read).expect_err("loop value read before loop");
    assert!(
        err.contains("a value or exit of the loop read before it: `%v`"),
        "{err}"
    );
}
