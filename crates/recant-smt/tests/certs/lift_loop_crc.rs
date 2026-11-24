//! The reflected-CRC step and the read-only slice load bracket of an
//! in-place loop (#749, `recant_smt::lift_loop_crc`,
//! `recant_smt::lift_load_loop`) on RV32IM's real loops:
//! `suite::checksum::crc32c_word` (form B, one step) and
//! `kernels::crc32::checksum` (form A, 8 steps sharing `kp` on a loaded
//! byte: one byte step since #765, `recant_smt::lift_loop_crc_byte`).
//! Tier 1: `lift-struct` takes both, and refuses each near miss by name (a
//! polynomial with bit 31 clear, a wrong control bit, a control bit not
//! given back its 0, `kp` set to another word, a temporary the relation
//! does not state as 0, a read of the load after its bracket closes, the
//! index updated inside the bracket). Tier 3: Z3 proves the steps' and the
//! bound's lemmas and refutes their near misses.

use crate::support::{prove, z3};
use recant_lift::Lifted;
use recant_lift::relation::Holds;
use recant_smt::cert::Outcome;
use recant_smt::llvm_ir::{self, Func};
use recant_smt::{lift_load_loop, lift_loop_crc, lift_struct};
use recant_syntax::ast::{ExprKind, Stmt, StmtKind, UpdateOp};

const SUITE: &str = include_str!("../../../recant-lift-kernels/ir32/suite.ll");
pub(crate) const KERNELS: &str = include_str!("../../../recant-lift-kernels/ir32/kernels.ll");
const WORD: &str = "5suite8checksum11crc32c_word(";
pub(crate) const CHECKSUM: &str = "7kernels5crc328checksum(";
pub(crate) const CAP: u32 = 43;

pub(crate) fn sym(ir: &str, at: &str) -> String {
    let line = ir
        .lines()
        .find(|l| l.starts_with("define ") && l.contains(at))
        .unwrap_or_else(|| panic!("{at}"));
    let rest = &line[line.find(" @").expect("@") + 2..];
    rest[..rest.find('(').expect("(")].to_string()
}

fn caps(ir: &str) -> Vec<(&'static str, u32)> {
    match ir.contains(CHECKSUM) {
        true => vec![("data.0", CAP)],
        false => Vec::new(),
    }
}

/// The checker's reading and the lift of function `at` of `ir`.
pub(crate) fn both(ir: &str, at: &str) -> (Func, Lifted) {
    let s = sym(ir, at);
    let f = llvm_ir::read_with(ir, &s, &caps(ir)).unwrap_or_else(|e| panic!("{e}"));
    let l = recant_lift::lift_with(ir, &s, &caps(ir)).unwrap_or_else(|e| panic!("{e}"));
    (f, l)
}

/// `ir` with the one line of the function `at` that contains `needle`
/// replaced by `with`.
pub(crate) fn edit(ir: &str, at: &str, needle: &str, with: &str) -> String {
    let def = ir.find(&format!("@{}(", sym(ir, at))).expect("define");
    let end = def + ir[def..].find("\n}\n").expect("function end");
    assert_eq!(ir[def..end].matches(needle).count(), 1, "{needle}");
    let at = def + ir[def..end].find(needle).expect("needle");
    let start = ir[..at].rfind('\n').map_or(0, |i| i + 1);
    let end = at + ir[at..].find('\n').expect("line end");
    format!("{}{with}{}", &ir[..start], &ir[end..])
}

/// The checker's reading of `ir` (edited) against `l`.
pub(crate) fn checked(ir: &str, at: &str, l: &Lifted) -> Result<(), String> {
    let f = llvm_ir::read_with(ir, &sym(ir, at), &caps(ir)).unwrap_or_else(|e| panic!("{e}"));
    lift_struct::check(&f, l).map(|_| ())
}

/// The body of the first loop of `stmts`.
fn body(stmts: &mut [Stmt]) -> Option<&mut Vec<Stmt>> {
    for s in stmts {
        match &mut s.kind {
            StmtKind::Loop { b, .. } => return Some(b),
            StmtKind::If { t, f, .. } => {
                if let Some(b) = body(t) {
                    return Some(b);
                }
                if let Some(b) = body(f) {
                    return Some(b);
                }
            }
            _ => {}
        }
    }
    None
}

/// `l` with its first loop's body changed by `with`.
pub(crate) fn mutant(l: &Lifted, with: impl FnOnce(&mut Vec<Stmt>)) -> Lifted {
    let mut m = l.clone();
    with(body(&mut m.program.procs[0].body).expect("a loop"));
    m
}

/// `s` is `t ^= x >> 31`: its shift's amount, to change.
pub(crate) fn top(s: &mut Stmt) -> Option<&mut u32> {
    match &mut s.kind {
        StmtKind::Update {
            op: UpdateOp::Xor,
            e,
            ..
        } => match &mut e.kind {
            ExprKind::Shift(_, _, k) if *k == 31 => Some(k),
            _ => None,
        },
        _ => None,
    }
}

pub(crate) fn is_mem(s: &Stmt) -> bool {
    matches!(s.kind, StmtKind::Mem { .. })
}

#[test]
fn both_loops_lift_in_place_and_pass_the_structural_check() {
    // (one step, no byte, no load) and (no step, one byte, one load):
    // `checksum`'s 8 steps on its loaded byte are one byte step (#765)
    for (ir, at, steps, bytes) in [(SUITE, WORD, 1, 0), (KERNELS, CHECKSUM, 0, 1)] {
        let (f, l) = both(ir, at);
        assert!(l.unrolled.is_empty(), "{at}");
        let found = lift_struct::check(&f, &l).unwrap_or_else(|e| panic!("{at}: {e}"));
        let n = |p: &str| found.lemmas.iter().filter(|c| c.name == p).count();
        assert_eq!(n("lift-rule reflected-CRC step"), steps, "{at}");
        assert_eq!(n("lift-rule reflected-CRC byte step"), bytes, "{at}");
        assert_eq!(n("lift-rule slice load loop bound"), bytes, "{at}");
    }
}

#[test]
fn near_misses_of_the_reflected_crc_step_are_refused() {
    let (_, l) = both(SUITE, WORD);
    // bit 31 of K clear (the lifter's statements unchanged: its `k` is the
    // same low 31 bits)
    let k31 = edit(
        SUITE,
        WORD,
        "%_12 = select i1 %1, i32 0, i32 -2097792136",
        "  %_12 = select i1 %1, i32 0, i32 49691512",
    );
    let e = checked(&k31, WORD, &l).expect_err("bit 31 clear");
    assert!(e.contains("bit 31 clear"), "{e}");
    // a wrong control bit: the step leaves when bit 0 is set, not clear
    // (rule cited for `%1`, so the step's shape is what refuses it)
    let ne = edit(
        SUITE,
        WORD,
        "%1 = icmp eq i32 %_9, 0",
        "  %1 = icmp ne i32 %_9, 0",
    );
    let mut cited_ne = l.clone();
    cited_ne.rules.insert("1".into(), "icmp.ne");
    let e = checked(&ne, WORD, &cited_ne).expect_err("icmp ne");
    assert!(e.contains("the body has statements left over"), "{e}");
    // a wrong control bit in the lifted program: bit 30 read
    let m = mutant(&l, |b| {
        let k = b.iter_mut().find_map(top).expect("t's first");
        *k = 30;
    });
    let (f, _) = both(SUITE, WORD);
    let e = lift_struct::check(&f, &m).expect_err("bit 30 read");
    assert!(e.contains("not the reflected-CRC step's"), "{e}");
    // the control bit not given back its 0: the step's last statement gone
    let m = mutant(&l, |b| {
        let i = b
            .iter_mut()
            .rposition(|s| top(s).is_some())
            .expect("t's last");
        b.remove(i);
    });
    let e = lift_struct::check(&f, &m).expect_err("t not zeroed");
    assert!(e.contains("not the reflected-CRC step's"), "{e}");
    // the relation states the control bit as any word, not 0
    let mut m = l.clone();
    let t = m
        .program
        .vars
        .iter()
        .position(|v| v.text.contains("crc_t"))
        .expect("t");
    m.headers[0].holds[t] = Holds::Any;
    let e = lift_struct::check(&f, &m).expect_err("t not stated 0");
    assert!(e.contains("does not state the temporary"), "{e}");
}

#[test]
fn near_misses_of_the_held_polynomial_and_the_load_bracket_are_refused() {
    let (f, l) = both(KERNELS, CHECKSUM);
    // `kp` set to another word: the steps' `k` is the checker's own
    let m = mutant(&l, |b| match &mut b[1].kind {
        StmtKind::Update { e, .. } => e.kind = ExprKind::Lit(1_840_808_737),
        _ => panic!("no `kp ^= k` second"),
    });
    let e = lift_struct::check(&f, &m).expect_err("kp set to another word");
    assert!(e.contains("not the byte step's k 0x6db88320"), "{e}");
    // the index updated inside the open bracket: `i += 1` before it closes
    let m = mutant(&l, |b| {
        let close = b.iter().rposition(is_mem).expect("close");
        b.swap(close, close + 1);
    });
    let e = lift_struct::check(&f, &m).expect_err("index updated in the bracket");
    assert!(
        e.contains("which the open load's index reads, is updated"),
        "{e}"
    );
    // a read of the load's value after the bracket closes (the closed
    // temporary holds no value, so the read is not taken as fresh)
    let late = edit(
        KERNELS,
        CHECKSUM,
        "%_24.i = add nuw nsw i32 %i.sroa.0.0.i, 1",
        "  %_24.i = add nuw nsw i32 %i.sroa.0.0.i, 1\n  %late = zext i8 %b.i.i to i32",
    );
    // (the lifter's rule for `%late` cited, so the read is what fails)
    let mut cited = l.clone();
    cited.rules.insert("late".into(), "zext");
    let e = checked(&late, CHECKSUM, &cited).expect_err("read after close");
    assert!(e.contains("`%b.i.i` is read after"), "{e}");
    // a load at a non-zero constant offset (`data[i + 1]`): reads past `len`
    // and past `cap` on the last pass; both lifter and checker must refuse it
    let off1 = edit(
        KERNELS,
        CHECKSUM,
        "%_40.i = getelementptr inbounds nuw i8, ptr %data.0, i32 %i.sroa.0.0.i",
        "  %_40.0 = getelementptr inbounds nuw i8, ptr %data.0, i32 1\n  %_40.i = getelementptr inbounds nuw i8, ptr %_40.0, i32 %i.sroa.0.0.i",
    );
    let f_off1 = llvm_ir::read_with(&off1, &sym(&off1, CHECKSUM), &caps(&off1)).expect("reads");
    let m_off1 = shift_mem_base(&l, 1);
    let e = lift_struct::check(&f_off1, &m_off1).expect_err("non-zero offset");
    assert!(e.contains("non-zero offset"), "{e}");
    let l_off1 = recant_lift::lift_with(&off1, &sym(&off1, CHECKSUM), &caps(&off1));
    assert!(
        l_off1.as_ref().is_err_and(|_| true)
            || l_off1.as_ref().is_ok_and(|l| !l.unrolled.is_empty()),
        "lifter must not lift a non-zero offset slice load in place"
    );
    // a load from another slice than the counter's (`%e.0` of cap 8 while
    // counting `%data.1` of cap 43): both lifter and checker must refuse it
    let two_sig = "define dso_local noundef i32 @_RNvNtCs9CuNn8IFgV9_7kernels5crc328checksum(ptr noalias nofree noundef nonnull readonly captures(none) %data.0, i32 noundef range(i32 0, -2147483648) %data.1, ptr noalias nofree noundef nonnull readonly captures(none) %e.0, i32 noundef range(i32 0, -2147483648) %e.1) unnamed_addr #12 !guid !380 {";
    let two_valid = edit(
        KERNELS,
        CHECKSUM,
        "%data.0, i32 noundef range(i32 0, -2147483648) %data.1)",
        two_sig,
    );
    let two_forged = edit(
        &two_valid,
        CHECKSUM,
        "%_40.i = getelementptr inbounds nuw i8, ptr %data.0, i32 %i.sroa.0.0.i",
        "  %_40.i = getelementptr inbounds nuw i8, ptr %e.0, i32 %i.sroa.0.0.i",
    );
    let two_caps = [("data.0", CAP), ("e.0", 8)];
    let s = sym(&two_valid, CHECKSUM);
    let l_two = recant_lift::lift_with(&two_valid, &s, &two_caps).expect("valid 2-slice lifts");
    let f_forged = llvm_ir::read_with(&two_forged, &s, &two_caps).expect("forged 2-slice reads");
    let e_base = f_forged
        .memory
        .as_ref()
        .expect("memory")
        .arrays
        .iter()
        .find(|a| a.name == "e.0")
        .expect("e.0")
        .base;
    let m_forged = shift_mem_base(&l_two, e_base);
    let e = lift_struct::check(&f_forged, &m_forged).expect_err("wrong slice");
    assert!(e.contains("not the counter's slice"), "{e}");
    let l_forged = recant_lift::lift_with(&two_forged, &s, &two_caps);
    assert!(
        l_forged.as_ref().is_err_and(|_| true)
            || l_forged.as_ref().is_ok_and(|l| !l.unrolled.is_empty()),
        "lifter must not lift a mismatched-slice load in place"
    );
}

/// `l` with each `StmtKind::Mem` base in its first loop shifted from 0 to `base`.
fn shift_mem_base(l: &Lifted, base: u32) -> Lifted {
    assert_ne!(base, 0, "expected a non-zero shifted base");
    mutant(l, |b| {
        let mut changed = 0usize;
        for s in b.iter_mut() {
            if let StmtKind::Mem { e, .. } = &mut s.kind {
                *e = recant_lift::store::bounded_address(base, 0, e.clone());
                changed += 1;
            }
        }
        assert_eq!(
            changed, 2,
            "expected open and close load bracket statements"
        );
    })
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn the_steps_and_the_bound_are_proved_and_their_near_misses_refuted() {
    let z3 = z3();
    let verdict = |c: &recant_smt::cert::Certificate| {
        let v = prove(&z3, c).expect("z3");
        println!(
            "{}: {:?} rlimit {} in {:.2}s",
            c.name, v.outcome, v.rlimit, v.secs
        );
        v.outcome
    };
    let (f, _) = both(SUITE, WORD);
    let (b, i) = last(&f, "2");
    for hoisted in [false, true] {
        let c = lift_loop_crc::lemma(&f, b, i, hoisted, None).expect("lemma");
        assert_eq!(verdict(&c), Outcome::Proved);
    }
    // bit 31 of K clear: the step's word differs
    let k31 = edit(
        SUITE,
        WORD,
        "%_12 = select i1 %1, i32 0, i32 -2097792136",
        "  %_12 = select i1 %1, i32 0, i32 49691512",
    );
    let g = llvm_ir::read_with(&k31, &sym(&k31, WORD), &[]).expect("reads");
    let c = lift_loop_crc::lemma(&g, b, i, false, None).expect("lemma");
    assert!(matches!(verdict(&c), Outcome::Refuted(_)));
    // a wrong control bit, and a control bit not given back its 0
    let k = recant_lift::ops::lit(49_691_512);
    let mut wrong = recant_lift::rules::crc_step("x0", "x1", None, k.clone());
    *top(&mut wrong[1]).expect("t's first") = 30;
    let mut dirty = recant_lift::rules::crc_step("x0", "x1", None, k);
    dirty.pop();
    for stmts in [wrong, dirty] {
        let c = lift_loop_crc::lemma(&f, b, i, false, Some(stmts)).expect("lemma");
        assert!(matches!(verdict(&c), Outcome::Refuted(_)));
    }
    // form A, with `d`
    let (f, _) = both(KERNELS, CHECKSUM);
    let (b, i) = last(&f, "_0.sroa.0.0.i.7.i.i.i");
    assert_eq!(
        verdict(&lift_loop_crc::lemma(&f, b, i, true, None).expect("lemma")),
        Outcome::Proved
    );
    // the bound, and its near misses: no entry fact, a step of 2, an
    // `ult` exit
    assert_eq!(
        verdict(&lift_load_loop::lemma(1, "eq", true, CAP).expect("lemma")),
        Outcome::Proved
    );
    for (step, exit, entry) in [(1, "eq", false), (2, "eq", true), (1, "ult", true)] {
        let c = lift_load_loop::lemma(step, exit, entry, CAP).expect("lemma");
        assert!(
            matches!(verdict(&c), Outcome::Refuted(_)),
            "{step} {exit} {entry}"
        );
    }
}

/// The block and the index of instruction `%n` of `f`.
pub(crate) fn last(f: &Func, n: &str) -> (usize, usize) {
    for (b, blk) in f.blocks.iter().enumerate() {
        if let Some(i) = blk.insts.iter().position(|x| x.name.as_deref() == Some(n)) {
            return (b, i);
        }
    }
    panic!("no %{n}")
}
