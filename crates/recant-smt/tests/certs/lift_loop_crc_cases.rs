//! Opt-in reflected-CRC step, hoisted polynomial, and read-only slice load
//! bracket tests (#749, #777, `recant_smt::lift_loop_crc`,
//! `recant_smt::lift_load_loop`).

use crate::lift_loop_crc::{
    CAP, CHECKSUM, KERNELS, KL, STEP, around, both, caps, checked, edit, is_mem, kept, last,
    mutant, rename, sym, top, two_loops, var_at, var_named,
};
use crate::support::{prove, z3};
use recant_ast::ast::{Stmt, StmtKind, UpdateOp};
use recant_lift::Lifted;
use recant_lift::relation::Holds;
use recant_smt::cert::Outcome;
use recant_smt::{lift_load_loop, lift_loop_crc, lift_struct, llvm_ir};

const SUITE: &str = include_str!("../../../recant-lift-kernels/ir32/suite.ll");
const WORD: &str = "5suite8checksum11crc32c_word(";

#[test]
#[ignore = "audit: periodic CRC loop SMT proof"]
fn opt_in_both_loops_lift_in_place_and_pass_the_structural_check() {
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
#[ignore = "audit: periodic CRC loop SMT proof"]
fn opt_in_near_misses_of_the_reflected_crc_step_are_refused() {
    let (_, l) = both(SUITE, WORD);
    let k31 = edit(
        SUITE,
        WORD,
        "%_12 = select i1 %1, i32 0, i32 -2097792136",
        "  %_12 = select i1 %1, i32 0, i32 49691512",
    );
    let e = checked(&k31, WORD, &l).expect_err("bit 31 clear");
    assert!(e.contains("bit 31 clear"), "{e}");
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
    let m = mutant(&l, |b| {
        let k = b.iter_mut().find_map(top).expect("t's first");
        *k = 30;
    });
    let (f, _) = both(SUITE, WORD);
    let e = lift_struct::check(&f, &m).expect_err("bit 30 read");
    assert!(e.contains("not the reflected-CRC step's"), "{e}");
    let m = mutant(&l, |b| {
        let i = b
            .iter_mut()
            .rposition(|s| top(s).is_some())
            .expect("t's last");
        b.remove(i);
    });
    let e = lift_struct::check(&f, &m).expect_err("t not zeroed");
    assert!(e.contains("not the reflected-CRC step's"), "{e}");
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

fn set_kp(kp: &str, k: u32) -> Stmt {
    recant_lift::walk::update(UpdateOp::Xor, kp, recant_lift::ops::lit(k))
}

#[test]
#[ignore = "audit: periodic CRC loop SMT proof"]
fn opt_in_the_lifter_hoists_kp_around_checksums_loop_only() {
    let (_, l) = both(KERNELS, CHECKSUM);
    let kp = var_named(&l, "crc_k");
    let mut seen = false;
    around(&l, |s, at| {
        let want = set_kp(&kp, KL).kind;
        assert_eq!(s[at - 1].kind, want, "kp set right before the loop");
        assert_eq!(s[at + 1].kind, want, "kp given back right after");
        seen = true;
    });
    assert!(seen);
    assert_eq!(l.headers[0].holds[var_at(&l, "crc_k")], Holds::Const(KL));
    mutant(&l, |b| {
        let writes = |s: &Stmt| matches!(&s.kind, StmtKind::Update { x, .. } if x.text == kp);
        assert!(!b.iter().any(writes), "the body writes kp");
    });
    let (_, w) = both(SUITE, WORD);
    assert!(!w.program.vars.iter().any(|v| v.text.contains("crc_k")));
    let consts =
        |h: &recant_lift::relation::Header| h.holds.iter().any(|x| matches!(x, Holds::Const(_)));
    assert!(!w.headers.iter().any(consts), "{:?}", w.headers);
}

#[test]
#[ignore = "audit: periodic CRC loop SMT proof"]
fn opt_in_near_misses_of_the_hoisted_polynomial_are_refused() {
    let (f, l) = both(KERNELS, CHECKSUM);
    let kp = var_named(&l, "crc_k");
    let at = var_at(&l, "crc_k");
    let refused = |what: &str, m: &Lifted, want: &str| {
        let e = lift_struct::check(&f, m).expect_err(what);
        assert!(e.contains(want), "{what}: want {want:?}, got {e:?}");
    };
    let m = around(&l, |s, i| drop(s.remove(i - 1)));
    refused("no kp before", &m, &format!("states `{kp}` as Const"));
    let m = around(&l, |s, i| drop(s.remove(i + 1)));
    refused(
        "no kp after",
        &m,
        "`kp` is not given back its 0 after the loop",
    );
    let m = around(&l, |s, i| s[i + 1] = set_kp(&kp, KL ^ 1));
    refused(
        "wrong kp after",
        &m,
        "`kp` is not given back its 0 after the loop",
    );
    let m = around(&l, |s, i| s[i - 1] = set_kp(&kp, KL ^ 1));
    refused(
        "wrong kp before",
        &m,
        "`kp` is not given back its 0 after the loop",
    );
    let m = around(&l, |s, i| {
        s[i - 1] = set_kp(&kp, KL ^ 1);
        s[i + 1] = set_kp(&kp, KL ^ 1);
    });
    refused("wrong kp around", &m, &format!("states `{kp}` as Const"));
    let mut m = around(&l, |s, i| {
        s[i - 1] = set_kp(&kp, KL ^ 1);
        s[i + 1] = set_kp(&kp, KL ^ 1);
    });
    m.headers[0].holds[at] = Holds::Const(KL ^ 1);
    refused("kp another word", &m, "not the byte step's k 0x6db88320");
    let mut m = around(&l, |s, i| {
        let (pre, post) = (s.remove(i - 1), s.remove(i));
        let StmtKind::Loop { b, .. } = &mut s[i - 1].kind else {
            panic!("the loop");
        };
        b.insert(1, pre);
        b.push(post);
    });
    m.headers[0].holds[at] = Holds::Zero;
    refused("kp in the body", &m, "no load statement");
    let rem = var_named(&l, "_rem_bb8");
    let mut m = l.clone();
    rename(&mut m.program.procs[0].body, &kp, &rem);
    refused("kp the countdown", &m, "the statement is not a loop");
    let x = var_named(&l, "init_sroa");
    let mut m = l.clone();
    rename(&mut m.program.procs[0].body, &kp, &x);
    refused("kp a state variable", &m, "the statement is not a loop");
    let t = var_named(&l, "crc_t");
    let mut m = l.clone();
    rename(&mut m.program.procs[0].body, &kp, &t);
    m.headers[0].holds.swap(at, var_at(&l, "crc_t"));
    refused("kp the control bit", &m, "is not a fresh clean temporary");
    for (what, x, want) in [
        ("Zero", Holds::Zero, format!("states `{kp}` as Zero")),
        (
            "Any",
            Holds::Any,
            format!("does not state `{kp}` as the constant"),
        ),
        (
            "Const(k ^ 1)",
            Holds::Const(KL ^ 1),
            format!("states `{kp}` as Const"),
        ),
    ] {
        let mut m = l.clone();
        m.headers[0].holds[at] = x;
        refused(what, &m, &want);
    }
    let mut m = l.clone();
    m.headers[0].holds[var_at(&l, "crc_t")] = Holds::Const(KL);
    refused("Const at t", &m, &format!("states `{t}` as Const"));
    let (_, uf, ul) =
        crate::lift_checker_cases::lift_sym(crate::support::gaps_ir(), "gaps::ops_const_loop");
    assert!(!ul.unrolled.is_empty());
    let mut m = ul.clone();
    let h = m
        .headers
        .iter_mut()
        .find(|h| h.iteration.is_some())
        .expect("a mark");
    let z = h.holds.iter().position(|x| *x == Holds::Zero).expect("a 0");
    h.holds[z] = Holds::Const(1);
    lift_struct::check(&uf, &ul).expect("the unrolled lift passes");
    let e = lift_struct::check(&uf, &m).expect_err("Const at a mark");
    assert!(e.contains("as Const(1)"), "{e}");
    let mut m = l.clone();
    let body = &mut m.program.procs[0].body;
    let copy = body
        .iter()
        .position(|s| matches!(&s.kind, StmtKind::Update { x, .. } if x.text == "out"))
        .expect("the copy");
    body.insert(copy + 1, set_kp(&kp, 1));
    refused(
        "kp in E",
        &m,
        &format!("the erase half leaves `{kp}` not 0"),
    );
}

#[test]
#[ignore = "audit: periodic CRC loop SMT proof"]
fn opt_in_a_loop_after_a_hoisted_loop_states_kp_as_any() {
    let ir = two_loops();
    let (f, l) = both(&ir, CHECKSUM);
    assert!(l.unrolled.is_empty());
    assert_eq!(l.headers.len(), 2, "{:?}", l.headers);
    let at = var_at(&l, "crc_k");
    assert_eq!(l.headers[0].holds[at], Holds::Const(KL));
    assert_eq!(l.headers[1].holds[at], Holds::Any);
    lift_struct::check(&f, &l).unwrap_or_else(|e| panic!("{e}"));
    let mut m = l.clone();
    m.headers[1].holds[at] = Holds::Zero;
    let e = lift_struct::check(&f, &m).expect_err("kp stated 0 at the second loop");
    assert!(e.contains("as Zero"), "{e}");
}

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
        assert_eq!(changed, 1, "expected the direct load statement");
    })
}

#[test]
#[ignore = "audit: periodic CRC loop SMT proof"]
fn opt_in_near_misses_of_the_load_bracket_are_refused() {
    let ir = kept();
    let (f, l) = both(&ir, CHECKSUM);
    let m = mutant(&l, |b| {
        let close = b.iter().rposition(is_mem).expect("close");
        b.swap(close, close + 1);
    });
    let e = lift_struct::check(&f, &m).expect_err("index updated in the bracket");
    assert!(
        e.contains("which the open load's index reads, is updated"),
        "{e}"
    );
    let late = edit(
        &ir,
        CHECKSUM,
        STEP,
        &format!("  {STEP}\n  %late = zext i8 %b.i.i to i32"),
    );
    let mut cited = l.clone();
    cited.rules.insert("late".into(), "zext");
    let e = checked(&late, CHECKSUM, &cited).expect_err("read after close");
    assert!(e.contains("`%b.i.i` is read after"), "{e}");
    let again = edit(
        &ir,
        CHECKSUM,
        STEP,
        &format!("  %b2 = load i8, ptr %_40.i, align 1\n  {STEP}"),
    );
    let mut cited = l.clone();
    cited.rules.insert("b2".into(), "load");
    let e = checked(&again, CHECKSUM, &cited).expect_err("second load");
    assert!(e.contains("a second load in one in-place loop"), "{e}");
    let (f, l) = both(KERNELS, CHECKSUM);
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
    let e = lift_struct::check(&f, &shift_mem_base(&l, 1)).expect_err("wrong base");
    assert!(e.contains("not its rule load's instance"), "{e}");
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

#[test]
#[ignore = "audit: periodic CRC loop SMT proof"]
fn opt_in_the_steps_and_the_bound_are_proved_and_their_near_misses_refuted() {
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
    let k31 = edit(
        SUITE,
        WORD,
        "%_12 = select i1 %1, i32 0, i32 -2097792136",
        "  %_12 = select i1 %1, i32 0, i32 49691512",
    );
    let g = llvm_ir::read_with(&k31, &sym(&k31, WORD), &[]).expect("reads");
    let c = lift_loop_crc::lemma(&g, b, i, false, None).expect("lemma");
    assert!(matches!(verdict(&c), Outcome::Refuted(_)));
    let k = recant_lift::ops::lit(49_691_512);
    let mut wrong = recant_lift::rules::crc_step("x0", "x1", None, k.clone());
    *top(&mut wrong[1]).expect("t's first") = 30;
    let mut dirty = recant_lift::rules::crc_step("x0", "x1", None, k);
    dirty.pop();
    for stmts in [wrong, dirty] {
        let c = lift_loop_crc::lemma(&f, b, i, false, Some(stmts)).expect("lemma");
        assert!(matches!(verdict(&c), Outcome::Refuted(_)));
    }
    let (f, _) = both(KERNELS, CHECKSUM);
    let (b, i) = last(&f, "_0.sroa.0.0.i.7.i.i.i");
    assert_eq!(
        verdict(&lift_loop_crc::lemma(&f, b, i, true, None).expect("lemma")),
        Outcome::Proved
    );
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
