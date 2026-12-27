//! Shared RV32IM CRC loop test fixtures and helpers (`lift_loop_down`,
//! `lift_erase`, `lift_loop_crc_cases`, and `lift_loop_crc_byte`).

#[cfg(feature = "opt-in")]
use recant_ast::ast::{Expr, ExprKind, UpdateOp};
use recant_ast::ast::{Stmt, StmtKind};
use recant_lift::Lifted;
#[cfg(feature = "opt-in")]
use recant_smt::lift_struct;
use recant_smt::llvm_ir::{self, Func};

pub(crate) const KERNELS: &str = include_str!("../../../recant-lift-kernels/ir32/kernels.ll");
pub(crate) const CHECKSUM: &str = "7kernels5crc328checksum(";
pub(crate) const CAP: u32 = 43;
/// `checksum`'s polynomial's low 31 bits, the `k` that `kp` holds.
#[cfg(feature = "opt-in")]
pub(crate) const KL: u32 = 0x6db8_8320;
/// The instruction after `checksum`'s byte chain: the counter's step.
#[cfg(feature = "opt-in")]
pub(crate) const STEP: &str = "%_24.i = add nuw nsw i32 %i.sroa.0.0.i, 1";

pub(crate) fn sym(ir: &str, at: &str) -> String {
    let line = ir
        .lines()
        .find(|l| l.starts_with("define ") && l.contains(at))
        .unwrap_or_else(|| panic!("{at}"));
    let rest = &line[line.find(" @").expect("@") + 2..];
    rest[..rest.find('(').expect("(")].to_string()
}

pub(crate) fn caps(ir: &str) -> Vec<(&'static str, u32)> {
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
#[cfg(feature = "opt-in")]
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

#[cfg(feature = "opt-in")]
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
#[cfg(feature = "opt-in")]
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
#[cfg(feature = "opt-in")]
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

#[cfg(feature = "opt-in")]
pub(crate) fn is_mem(s: &Stmt) -> bool {
    matches!(s.kind, StmtKind::Mem { .. })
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

/// `checksum`'s load of its byte.
#[cfg(feature = "opt-in")]
pub(crate) const LOAD: &str = "%b.i.i = load i8, ptr %_40.i";

/// `checksum` with its byte also read outside the chain (`%kept`, right
/// after the load): the direct load does not apply, so the byte is loaded
/// into a bracket.
#[cfg(feature = "opt-in")]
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

/// The block and the index of instruction `%n` of `f`.
#[cfg(feature = "opt-in")]
pub(crate) fn last(f: &Func, n: &str) -> (usize, usize) {
    for (b, blk) in f.blocks.iter().enumerate() {
        if let Some(i) = blk.insts.iter().position(|x| x.name.as_deref() == Some(n)) {
            return (b, i);
        }
    }
    panic!("no %{n}")
}
