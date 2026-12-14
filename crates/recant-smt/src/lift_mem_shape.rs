//! Layout and inline wrapper shape verification for [`crate::lift_mem`].
//!
//! Verifies that the lifter's array layout matches the checker's reading and
//! that wrapped `main` is either the classic inline form
//! (`<load moves>; <scalar main>; <store moves>`) or the `#685` store-through
//! form (`<load moves>; C; copy_rets; <stream>; inv(C)`).

use crate::llvm_ir::Func;
use recant_ast::ast::{Expr, ExprKind, MemOp, Name, Stmt, StmtKind};
use recant_ast::check::MAIN;
use recant_lift::{Contract, Lifted};
use std::collections::HashSet;

/// An array's layout: name, bytes, width, base, a table's words, a
/// written array's shadow (#387), and whether it is a slice (#773).
type Layout<'a> = (&'a str, u32, u32, u32, Option<&'a [u32]>, Option<u32>, bool);

/// Verified inline wrapper shape extracted by [`rules`].
pub(crate) enum Shape {
    Classic {
        load: Vec<Stmt>,
        save: Vec<Stmt>,
    },
    StoreThrough {
        load: Vec<Stmt>,
        copy_stored: Vec<Stmt>,
        stream: Vec<Stmt>,
        dropped: Vec<usize>,
    },
}

fn is_mem(s: &Stmt) -> bool {
    matches!(s.kind, StmtKind::Mem { .. })
}

fn is_update_or_mem(s: &Stmt) -> bool {
    matches!(s.kind, StmtKind::Update { .. } | StmtKind::Mem { .. })
}

/// Does `stmts` contain any `Mem` (or conservatively `Call`/`Uncall`)
/// statement at any nesting depth?
fn has_mem(stmts: &[Stmt]) -> bool {
    stmts.iter().any(|s| match &s.kind {
        StmtKind::Mem { .. } | StmtKind::Call(_) | StmtKind::Uncall(_) => true,
        StmtKind::If { t, f, .. } => has_mem(t) || has_mem(f),
        StmtKind::Loop { b, r, .. } => has_mem(b) || has_mem(r),
        StmtKind::Skip
        | StmtKind::Update { .. }
        | StmtKind::Swap(_, _)
        | StmtKind::Park { .. }
        | StmtKind::Wake { .. }
        | StmtKind::Burn(_)
        | StmtKind::InExch(_)
        | StmtKind::InEnd(_)
        | StmtKind::OutCommit(_) => false,
    })
}

/// Does `stmts` contain any `MemOp::Exch` (or conservatively `Call`/`Uncall`)
/// statement that could write memory at any nesting depth?
fn has_mem_write(stmts: &[Stmt]) -> bool {
    stmts.iter().any(|s| match &s.kind {
        StmtKind::Mem {
            op: MemOp::Exch, ..
        }
        | StmtKind::Call(_)
        | StmtKind::Uncall(_) => true,
        StmtKind::If { t, f, .. } => has_mem_write(t) || has_mem_write(f),
        StmtKind::Loop { b, r, .. } => has_mem_write(b) || has_mem_write(r),
        StmtKind::Mem { op: MemOp::Xor, .. }
        | StmtKind::Skip
        | StmtKind::Update { .. }
        | StmtKind::Swap(_, _)
        | StmtKind::Park { .. }
        | StmtKind::Wake { .. }
        | StmtKind::Burn(_)
        | StmtKind::InExch(_)
        | StmtKind::InEnd(_)
        | StmtKind::OutCommit(_) => false,
    })
}

fn expr_mentions(e: &Expr, names: &HashSet<&str>) -> bool {
    match &e.kind {
        ExprKind::Lit(_) => false,
        ExprKind::Var(n) => names.contains(n.text.as_str()),
        ExprKind::Bin(_, a, b) => expr_mentions(a, names) || expr_mentions(b, names),
        ExprKind::Not(a) | ExprKind::Shift(_, a, _) => expr_mentions(a, names),
        ExprKind::Wide(_, args) => args.iter().any(|a| expr_mentions(a, names)),
    }
}

/// Conservatively check whether `stmts` could read or write any variable in
/// `names` (calls/uncalls conservatively return `true`).
fn mentions_any(stmts: &[Stmt], names: &HashSet<&str>) -> bool {
    stmts.iter().any(|s| match &s.kind {
        StmtKind::Skip => false,
        StmtKind::Update { x, e, .. } | StmtKind::Mem { x, e, .. } => {
            names.contains(x.text.as_str()) || expr_mentions(e, names)
        }
        StmtKind::Swap(a, b) => names.contains(a.text.as_str()) || names.contains(b.text.as_str()),
        StmtKind::Park { x, .. }
        | StmtKind::Wake { x, .. }
        | StmtKind::Burn(x)
        | StmtKind::InExch(x)
        | StmtKind::InEnd(x)
        | StmtKind::OutCommit(x) => names.contains(x.text.as_str()),
        StmtKind::If { c, t, f, d } => {
            expr_mentions(c, names)
                || expr_mentions(d, names)
                || mentions_any(t, names)
                || mentions_any(f, names)
        }
        StmtKind::Loop { a, b, r, c } => {
            expr_mentions(a, names)
                || expr_mentions(c, names)
                || mentions_any(b, names)
                || mentions_any(r, names)
        }
        StmtKind::Call(_) | StmtKind::Uncall(_) => true,
    })
}

/// Verify store-through shape (`<load>; C; copy_rets; <stream>; inv(C)`):
/// never for an erased program, and the scalar core must end with `inv(C)`.
fn match_store_through(
    f: &Func,
    l: &Lifted,
    core: &[Stmt],
    main: &[Stmt],
    load_len: usize,
    save_len: usize,
) -> Option<Shape> {
    let m = f.memory.as_ref()?;
    let w = l.memory.as_ref()?;
    // an erased program (#762) has no `inv(C)` tail to stream around
    if l.contract != Contract::Copy
        || l.erased
        || m.arrays.iter().any(|a| a.shadow.is_some())
        || save_len < 2
        || l.program.procs.len() != 1
        || w.program.procs.len() != 1
        || l.outputs.len() != f.rets.len()
    {
        return None;
    }
    let rets = f.rets.len() - save_len;
    let stored_outs = &l.outputs[rets..];
    if stored_outs.iter().any(|&i| i >= l.program.vars.len()) {
        return None;
    }
    let uniq: HashSet<usize> = stored_outs.iter().copied().collect();
    if uniq.len() != save_len {
        return None;
    }
    let dropped: Vec<usize> = stored_outs[1..].to_vec();
    if !l.outputs[..rets]
        .iter()
        .all(|&r| dropped.iter().all(|&d| r < d))
    {
        return None;
    }
    let expected_vars: Vec<Name> = l
        .program
        .vars
        .iter()
        .enumerate()
        .filter(|(i, _)| !dropped.contains(i))
        .map(|(_, v)| v.clone())
        .collect();
    if w.program.vars != expected_vars {
        return None;
    }
    let n_out = f.rets.len();
    if core.len() < n_out || !(core.len() - n_out).is_multiple_of(2) {
        return None;
    }
    let c_len = (core.len() - n_out) / 2;
    if main.len() != load_len + core.len() + save_len {
        return None;
    }
    let c = &core[..c_len];
    let copy_rets = &core[c_len..c_len + rets];
    let copy_stored = &core[c_len + rets..c_len + n_out];
    let inv_c = &core[c_len + n_out..];

    let load = &main[..load_len];
    let w_c = &main[load_len..load_len + c_len];
    let w_copy_rets = &main[load_len + c_len..load_len + c_len + rets];
    let stream_start = load_len + c_len + rets;
    let stream_end = stream_start + 2 * save_len;
    let stream = &main[stream_start..stream_end];
    let w_inv_c = &main[stream_end..];

    let stored_names: HashSet<&str> = stored_outs
        .iter()
        .map(|&i| l.program.vars[i].text.as_str())
        .collect();
    // the core itself ends with `inv(C)`, not some other tail
    let undone = crate::lift_cfg::inv(c).ok()?;
    let ok = load.iter().all(is_mem)
        && inv_c == undone.as_slice()
        && w_c == c
        && w_copy_rets == copy_rets
        && w_inv_c == inv_c
        && !has_mem(c)
        && !has_mem_write(copy_rets)
        && !has_mem(inv_c)
        && !mentions_any(c, &stored_names)
        && !mentions_any(copy_rets, &stored_names)
        && !mentions_any(inv_c, &stored_names)
        && copy_stored.iter().all(is_update_or_mem)
        && stream.iter().all(is_update_or_mem);
    ok.then(|| Shape::StoreThrough {
        load: load.to_vec(),
        copy_stored: copy_stored.to_vec(),
        stream: stream.to_vec(),
        dropped,
    })
}

/// Do `w` and `l` have the same procedures but `main`, in the same
/// order, `main` last in `w`? The callees' procedures (#1026), which touch
/// no array: the wrap keeps them as the scalar program has them (#1031),
/// so its `main`'s calls run the scalar program's.
fn same_procedures(w: &recant_ast::ast::Program, l: &recant_ast::ast::Program) -> bool {
    let others = |p: &recant_ast::ast::Program| -> Vec<recant_ast::ast::Procedure> {
        p.procs
            .iter()
            .filter(|q| q.name.text != MAIN)
            .cloned()
            .collect()
    };
    w.procs.last().is_some_and(|m| m.name.text == MAIN) && others(w) == others(l)
}

/// The layout and shape rules checked before building any SMT query.
pub(crate) fn rules(f: &Func, l: &Lifted) -> Result<Shape, String> {
    let (Some(m), Some(w)) = (&f.memory, &l.memory) else {
        return Err("the reading and the lifted program do not both touch arrays".into());
    };
    let theirs: Vec<Layout> = w
        .memory
        .arrays
        .iter()
        .map(|a| {
            (
                a.param.as_str(),
                a.bytes,
                a.width,
                a.base,
                a.init.as_deref(),
                a.shadow,
                a.slice,
            )
        })
        .collect();
    let ours: Vec<Layout> = m
        .arrays
        .iter()
        .map(|a| {
            let init = a.init.as_deref();
            let (n, sh, sl) = (a.name.as_str(), a.shadow, a.slice);
            (n, a.bytes, a.width, a.base, init, sh, sl)
        })
        .collect();
    let their_words: Vec<(usize, u32, u32, bool)> = w
        .memory
        .words
        .iter()
        .map(|x| (x.array, x.index, x.width, x.stored))
        .collect();
    let our_words: Vec<(usize, u32, u32, bool)> = m
        .words
        .iter()
        .map(|x| (x.array, x.index, x.width, x.stored))
        .collect();
    if theirs != ours || their_words != our_words || w.memory.checked_msize() != Some(m.msize) {
        return Err(format!(
            "the lifter's layout {theirs:?} {their_words:?} (msize {:?}) is not the checker's {ours:?} {our_words:?} (msize {})",
            w.memory.checked_msize(),
            m.msize
        ));
    }
    let their_history: Vec<Option<u32>> = w.memory.arrays.iter().map(|a| a.history).collect();
    let our_history: Vec<Option<u32>> = m.arrays.iter().map(|a| a.history).collect();
    if their_history != our_history {
        return Err(format!(
            "the lifter's history regions {their_history:?} are not the checker's {our_history:?}"
        ));
    }
    let body = |p: &recant_ast::ast::Program, n: &str| {
        p.procs
            .iter()
            .find(|q| q.name.text == n)
            .map(|q| q.body.clone())
    };
    let core = body(&l.program, MAIN).ok_or("the scalar program has no main")?;
    let main = body(&w.program, MAIN).ok_or("the wrapped program has no main")?;
    let load_len = m.words.len();
    let save_len = m.words.iter().filter(|x| x.stored).count();
    let classic = main.len() == load_len + core.len() + save_len
        && main[load_len..load_len + core.len()] == core[..]
        && main[..load_len].iter().all(is_mem)
        && main[load_len + core.len()..].iter().all(is_mem)
        && w.program.vars == l.program.vars
        && same_procedures(&w.program, &l.program);
    let shape = if classic {
        Shape::Classic {
            load: main[..load_len].to_vec(),
            save: main[load_len + core.len()..].to_vec(),
        }
    } else if let Some(st) = match_store_through(f, l, &core, &main, load_len, save_len) {
        st
    } else {
        return Err(
            "the wrapped main is neither `<load moves>; <the scalar main>; <store moves>` nor a valid store-through wrapper".into(),
        );
    };
    let lowered = |p| recant_mir::lower::lower(p).map_err(|d| format!("{d:?}"));
    if lowered(&w.program)? != w.module || lowered(&l.program)? != l.module {
        return Err("a module is not the lowering of its syntax tree".into());
    }
    Ok(shape)
}
