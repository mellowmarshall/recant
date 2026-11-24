//! The reflected-CRC step, the hoisted polynomial and the read-only slice
//! load bracket of an in-place loop (#749, #777,
//! `recant_smt::lift_loop_crc`, `recant_smt::lift_load_loop`) on RV32IM's
//! real loops: `suite::checksum::crc32c_word` (form B, one step: no `kp`)
//! and `kernels::crc32::checksum` (form A, 8 steps sharing `kp` on a
//! loaded byte: one byte step since #765, `recant_smt::lift_loop_crc_byte`,
//! its byte loaded directly since #777). Tier 1: the lifter sets `kp`
//! right before the loop and gives it back its 0 right after it, its
//! header states `Holds::Const(k)` there (and `Holds::Any` at a later
//! loop); `lift-struct` takes both, and refuses each near miss by name (a
//! polynomial with bit 31 clear, a wrong control bit, a control bit not
//! given back its 0, `kp` missing, set to another word, kept in the body,
//! not given back its 0, the counter, a state variable or `t`, a constant
//! stated elsewhere or not stated, a temporary the relation does not state
//! as 0, `kp` written by the erase half, and on a bracketed byte a read of
//! the load after its bracket closes, the index updated inside the
//! bracket). Tier 3: Z3 proves the steps' and the bound's lemmas and
//! refutes their near misses.

use crate::support::{prove, z3};
use recant_lift::Lifted;
use recant_lift::relation::Holds;
use recant_smt::cert::Outcome;
use recant_smt::llvm_ir::{self, Func};
use recant_smt::{lift_load_loop, lift_loop_crc, lift_struct};
use recant_syntax::ast::{Expr, ExprKind, Stmt, StmtKind, UpdateOp};

const SUITE: &str = include_str!("../../../recant-lift-kernels/ir32/suite.ll");
pub(crate) const KERNELS: &str = include_str!("../../../recant-lift-kernels/ir32/kernels.ll");
const WORD: &str = "5suite8checksum11crc32c_word(";
pub(crate) const CHECKSUM: &str = "7kernels5crc328checksum(";
pub(crate) const CAP: u32 = 43;
/// `checksum`'s polynomial's low 31 bits, the `k` that `kp` holds.
pub(crate) const KL: u32 = 0x6db8_8320;
/// The instruction after `checksum`'s byte chain: the counter's step.
pub(crate) const STEP: &str = "%_24.i = add nuw nsw i32 %i.sroa.0.0.i, 1";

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

/// The list of statements that holds `stmts`' first loop, and its index.
fn holder(stmts: &mut Vec<Stmt>) -> Option<(&mut Vec<Stmt>, usize)> {
    if let Some(at) = stmts
        .iter()
        .position(|s| matches!(s.kind, StmtKind::Loop { .. }))
    {
        return Some((stmts, at));
    }
    for s in stmts.iter_mut() {
        if let StmtKind::If { t, f, .. } = &mut s.kind {
            if let Some(h) = holder(t) {
                return Some(h);
            }
            if let Some(h) = holder(f) {
                return Some(h);
            }
        }
    }
    None
}

/// `l` with the statements around its first loop changed by `with` (the
/// list that holds the loop, and the loop's index in it).
pub(crate) fn around(l: &Lifted, with: impl FnOnce(&mut Vec<Stmt>, usize)) -> Lifted {
    let mut m = l.clone();
    let (stmts, at) = holder(&mut m.program.procs[0].body).expect("a loop");
    with(stmts, at);
    m
}

/// The store index of `l`'s variable whose name has `part`.
pub(crate) fn var_at(l: &Lifted, part: &str) -> usize {
    l.program
        .vars
        .iter()
        .position(|v| v.text.contains(part))
        .unwrap_or_else(|| panic!("no {part}"))
}

/// The name of `l`'s variable whose name has `part`.
pub(crate) fn var_named(l: &Lifted, part: &str) -> String {
    l.program.vars[var_at(l, part)].text.clone()
}

fn rename_expr(e: &mut Expr, from: &str, to: &str) {
    match &mut e.kind {
        ExprKind::Var(n) if n.text == from => n.text = to.to_string(),
        ExprKind::Bin(_, a, b) => {
            rename_expr(a, from, to);
            rename_expr(b, from, to);
        }
        ExprKind::Not(a) | ExprKind::Shift(_, a, _) => rename_expr(a, from, to),
        _ => {}
    }
}

/// `stmts` with every read and write of `from` made one of `to`.
pub(crate) fn rename(stmts: &mut [Stmt], from: &str, to: &str) {
    for s in stmts {
        match &mut s.kind {
            StmtKind::Update { x, e, .. } | StmtKind::Mem { x, e, .. } => {
                if x.text == from {
                    x.text = to.to_string();
                }
                rename_expr(e, from, to);
            }
            StmtKind::Loop { a, b, r, c } => {
                rename_expr(a, from, to);
                rename_expr(c, from, to);
                rename(b, from, to);
                rename(r, from, to);
            }
            StmtKind::If { c, t, f, d } => {
                rename_expr(c, from, to);
                rename_expr(d, from, to);
                rename(t, from, to);
                rename(f, from, to);
            }
            _ => {}
        }
    }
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

/// `kp ^= k` on `kp`.
fn set_kp(kp: &str, k: u32) -> Stmt {
    recant_lift::walk::update(UpdateOp::Xor, kp, recant_lift::ops::lit(k))
}

#[test]
fn the_lifter_hoists_kp_around_checksums_loop_only() {
    // `checksum`: `kp ^= k` right before the loop and right after it, its
    // header states `Const(k)` at `kp`, and no statement of the body
    // writes it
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
    // `crc32c_word`: one step, no `kp`, no constant stated
    let (_, w) = both(SUITE, WORD);
    assert!(!w.program.vars.iter().any(|v| v.text.contains("crc_k")));
    let consts =
        |h: &recant_lift::relation::Header| h.holds.iter().any(|x| matches!(x, Holds::Const(_)));
    assert!(!w.headers.iter().any(consts), "{:?}", w.headers);
}

#[test]
fn near_misses_of_the_hoisted_polynomial_are_refused() {
    let (f, l) = both(KERNELS, CHECKSUM);
    let kp = var_named(&l, "crc_k");
    let at = var_at(&l, "crc_k");
    let refused = |what: &str, m: &Lifted, want: &str| {
        let e = lift_struct::check(&f, m).expect_err(what);
        assert!(e.contains(want), "{what}: want {want:?}, got {e:?}");
    };
    // `kp ^= k` missing before the loop: the header's constant is no
    // hoisted variable's
    let m = around(&l, |s, i| drop(s.remove(i - 1)));
    refused("no kp before", &m, &format!("states `{kp}` as Const"));
    // missing after the loop, or with another `k` after it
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
    // another `k` before it: not given back by the `k` after it, and with
    // that one changed too, the header's constant is not its word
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
    // `kp` set to another word throughout: the steps' `k` is the
    // checker's own
    let mut m = around(&l, |s, i| {
        s[i - 1] = set_kp(&kp, KL ^ 1);
        s[i + 1] = set_kp(&kp, KL ^ 1);
    });
    m.headers[0].holds[at] = Holds::Const(KL ^ 1);
    refused("kp another word", &m, "not the byte step's k 0x6db88320");
    // the old in-body form (#749): no hoisted `kp`, its header `Zero`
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
    // `kp` the countdown (#787), a state variable, or the control bit's `t`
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
    // the header's constant changed to 0, any word, or another word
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
    // a constant stated at another variable (the control bit's)
    let mut m = l.clone();
    m.headers[0].holds[var_at(&l, "crc_t")] = Holds::Const(KL);
    refused("Const at t", &m, &format!("states `{t}` as Const"));
    // a constant stated at an unrolled loop's mark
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
    // `kp` written by the erase half: it is not 0 at the end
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

/// `checksum` with a second loop after its CRC loop: `%acc` counts up from
/// the CRC's result once per byte, and the function returns it.
pub(crate) fn two_loops() -> String {
    let def = KERNELS
        .find(&format!("@{}(", sym(KERNELS, CHECKSUM)))
        .expect("define");
    let body = &KERNELS[def..def + KERNELS[def..].find("\n}\n").expect("end")];
    let line = body
        .lines()
        .find(|l| l.contains(".exit.loopexit: ; preds = %bb8.i"))
        .expect("the loop's exit block");
    let lx = &line[..line.find(':').expect(":")];
    let exit = lx.strip_suffix(".loopexit").expect(".loopexit");
    let second = format!(
        "  br label %bb9\n\nbb9:\n  %j = phi i32 [ %j.n, %bb9 ], [ 0, %{lx} ]\n  %acc = phi i32 [ %acc.n, %bb9 ], [ %15, %{lx} ]\n  %acc.n = add i32 %acc, 1\n  %j.n = add nuw nsw i32 %j, 1\n  %c9 = icmp eq i32 %j.n, %data.1\n  br i1 %c9, label %done9, label %bb9\n\ndone9:\n  br label %{exit}"
    );
    let ir = edit(KERNELS, CHECKSUM, &format!("br label %{exit}"), &second);
    let phi = format!("[ %15, %{lx} ]");
    let at = ir.rfind(&phi).expect("the exit phi");
    format!("{}[ %acc.n, %done9 ]{}", &ir[..at], &ir[at + phi.len()..])
}

#[test]
fn a_loop_after_a_hoisted_loop_states_kp_as_any() {
    // N1: after the CRC loop `kp` is 0 again but written, so the second
    // loop's header states it `Any` (`Zero` there is refused)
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

/// `checksum`'s load of its byte.
pub(crate) const LOAD: &str = "%b.i.i = load i8, ptr %_40.i";

/// `checksum` with its byte also read outside the chain (`%kept`, right
/// after the load): the direct load does not apply, so the byte is loaded
/// into a bracket. (A read after the chain, before the counter's step,
/// is refused by the checker's bracket, which closes at the first
/// instruction its closing statement is next.)
pub(crate) fn kept() -> String {
    let line = KERNELS
        .lines()
        .find(|l| l.contains(LOAD))
        .expect("the load");
    edit(
        KERNELS,
        CHECKSUM,
        LOAD,
        &format!("{line}\n  %kept = zext i8 %b.i.i to i32"),
    )
}

#[test]
fn near_misses_of_the_load_bracket_are_refused() {
    let ir = kept();
    let (f, l) = both(&ir, CHECKSUM);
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
        &ir,
        CHECKSUM,
        STEP,
        &format!("  {STEP}\n  %late = zext i8 %b.i.i to i32"),
    );
    // (the lifter's rule for `%late` cited, so the read is what fails)
    let mut cited = l.clone();
    cited.rules.insert("late".into(), "zext");
    let e = checked(&late, CHECKSUM, &cited).expect_err("read after close");
    assert!(e.contains("`%b.i.i` is read after"), "{e}");
    // a second load in the body after the byte step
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
    // a load at a non-zero constant offset (`data[i + 1]`): reads past `len`
    // and past `cap` on the last pass; both lifter and checker must refuse it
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
    // the base shifted on the real reading: not its rule load's instance
    let e = lift_struct::check(&f, &shift_mem_base(&l, 1)).expect_err("wrong base");
    assert!(e.contains("not its rule load's instance"), "{e}");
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
        // one direct load statement (#777)
        assert_eq!(changed, 1, "expected the direct load statement");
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
