//! Park-flag and borrow barrier guards for the optimization pipeline (#26, #1049).

use crate::pass;
use recant_mir::ir::{Block, Instr, Link, Module};
use recant_mir::{park, wf};

/// The flags at the barriers of each block of `main` (`None`: one the
/// run does not reach), in store order.
type Barriers = Vec<Option<Vec<Vec<park::Flag>>>>;

/// The barrier flags of [`flags_kept`], or `None` when `m` is not well
/// formed or the park-flag check finds a fault.
fn barriers(m: &Module) -> Option<(park::Sums, Barriers)> {
    park::barriers_main(&wf::check(m).ok()?).ok()
}

/// May the passes rewrite `m`, or keep `m` as a candidate?
/// A module with no flag always; one with a flag when it is well formed
/// and the park-flag check finds no fault in it.
pub fn parks_safe(m: &Module) -> bool {
    !m.has_io() && (!tracks_charge(m) || wf::check(m).is_ok_and(|c| park::check(&c).is_ok()))
}

/// May the passes keep `after`, a rewrite of `before` (#1049)? A module
/// with no flag always; else [`parks_safe`], and the same park flags at
/// every barrier: the summaries of every procedure for `call` and
/// `uncall`, and in each block of `main`, the flags at its entry, after
/// each flag instruction and each call, and at its end (`park::trace_main`;
/// so at every join, loop top and call too). The passes leave flag
/// instructions and calls where they are, so these line up.
pub fn flags_kept(before: &Module, after: &Module) -> bool {
    if !tracks_charge(before) && !tracks_charge(after) {
        return true;
    }
    match (barriers(before), barriers(after)) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

/// Cached park-flag and borrow barrier baseline for an optimization pass.
///
/// Because [`flags_kept`] accepts a candidate only when its settled summaries
/// and `main` barrier flags equal the base module's, the baseline is invariant
/// across accepted rewrites. Checking a single-procedure rewrite only re-walks
/// that procedure (when no recursive procedure reaches it) or `main`, reusing
/// the caller's incremental [`wf::Checked`].
pub(crate) struct FlagGuard {
    sums: park::Sums,
    barriers: Barriers,
    recursive_reached: Vec<bool>,
    pub(crate) main_borrowed: bool,
}

impl FlagGuard {
    pub(crate) fn new(m: &Module) -> Option<Self> {
        let checked = wf::check(m).ok()?;
        let (sums, barriers) = park::barriers_main(&checked).ok()?;
        let np = m.procs.len();
        let mut adj: Vec<Vec<usize>> = vec![Vec::new(); np];
        for (p, proc) in m.procs.iter().enumerate() {
            for b in &proc.blocks {
                for ins in &b.body {
                    if let Instr::Call { proc: callee, .. } = ins
                        && *callee < np
                        && !adj[p].contains(callee)
                    {
                        adj[p].push(*callee);
                    }
                }
            }
        }
        let mut recursive = vec![false; np];
        for (start, rec) in recursive.iter_mut().enumerate() {
            let mut seen = vec![false; np];
            let mut stack: Vec<usize> = adj[start].clone();
            while let Some(u) = stack.pop() {
                if u == start {
                    *rec = true;
                    break;
                }
                if !seen[u] {
                    seen[u] = true;
                    stack.extend(adj[u].iter().copied());
                }
            }
        }
        let mut recursive_reached = recursive.clone();
        let mut stack: Vec<usize> = (0..np).filter(|&p| recursive[p]).collect();
        while let Some(u) = stack.pop() {
            for &v in &adj[u] {
                if !recursive_reached[v] {
                    recursive_reached[v] = true;
                    stack.push(v);
                }
            }
        }
        Some(Self {
            sums,
            barriers,
            recursive_reached,
            main_borrowed: !m.main.borrowed.is_empty(),
        })
    }

    pub(crate) fn allows(&self, next: &wf::Checked, place: pass::Place) -> bool {
        match place {
            pass::Place::Main => {
                park::main_barriers_with_sums(next, &self.sums).is_ok_and(|b| b == self.barriers)
            }
            pass::Place::Proc(p) if !self.recursive_reached[p] => {
                park::check_proc_with_sums(next, p, &self.sums).is_ok_and(|(call, uncall)| {
                    call == self.sums.call[p] && uncall == self.sums.uncall[p]
                })
            }
            pass::Place::Proc(_) => park::barriers_main(next)
                .is_ok_and(|(sums, barriers)| sums == self.sums && barriers == self.barriers),
        }
    }
}

pub(crate) fn block_skips(b: &Block) -> bool {
    b.body.iter().any(|i| match i {
        Instr::Flag { op, .. } if op.is_io() => true,
        Instr::Update { e, .. } | Instr::Mem { addr: e, .. } => e.can_assert(),
        _ => false,
    }) || [&b.head, &b.tail]
        .into_iter()
        .any(|l| matches!(l, Link::Fork(f) if f.cond.can_assert()))
}

pub(crate) fn tracks_charge(m: &Module) -> bool {
    m.procs.iter().any(|p| !p.borrowed.is_empty()) || has_flags(m)
}

/// Does any procedure of `m` (the table or `main`) park, wake or burn?
pub fn has_flags(m: &Module) -> bool {
    m.procs.iter().chain([&m.main]).any(|p| {
        p.blocks
            .iter()
            .any(|b| b.body.iter().any(|i| matches!(i, Instr::Flag { .. })))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pass::Place;
    use recant_mir::ir::{Dir, Expr, FlagOp, Label, Proc, UpdateOp, Value};
    use std::sync::Arc;

    fn mk_module(vars: &[&str], procs: Vec<Proc>, main: Proc) -> Module {
        Module {
            vars: vars.iter().map(|s| (*s).to_owned()).collect(),
            procs,
            main,
        }
    }

    #[test]
    fn flag_guard_matches_flags_kept_on_main_proc_and_recursive_proc() {
        let p_nonrec = Proc {
            name: "leaf".into(),
            borrowed: vec![1],
            blocks: vec![Arc::new(Block {
                head: Link::Ends(vec![Value(0), Value(1)].into()),
                body: vec![Instr::Update {
                    op: UpdateOp::Add,
                    dst: Value(2),
                    src: Value(0),
                    e: Expr::Val(Value(1)),
                }],
                tail: Link::Ends(vec![Value(2), Value(1)].into()),
            })],
        };
        let p_rec = Proc {
            name: "rec".into(),
            borrowed: vec![],
            blocks: vec![Arc::new(Block {
                head: Link::Ends(vec![Value(0), Value(1)].into()),
                body: vec![Instr::Call {
                    dir: Dir::Forward,
                    proc: 1,
                    args: vec![Value(0), Value(1)].into(),
                    results: vec![Value(2), Value(3)].into(),
                }],
                tail: Link::Ends(vec![Value(2), Value(3)].into()),
            })],
        };
        let main = Proc {
            name: "main".into(),
            borrowed: vec![],
            blocks: vec![Arc::new(Block {
                head: Link::Ends(vec![Value(0), Value(1)].into()),
                body: vec![
                    Instr::Flag {
                        op: FlagOp::Park { z: false },
                        dst: Value(2),
                        src: Value(0),
                    },
                    Instr::Flag {
                        op: FlagOp::Wake { z: false },
                        dst: Value(3),
                        src: Value(2),
                    },
                    Instr::Call {
                        dir: Dir::Forward,
                        proc: 0,
                        args: vec![Value(3), Value(1)].into(),
                        results: vec![Value(4), Value(5)].into(),
                    },
                    Instr::Update {
                        op: UpdateOp::Add,
                        dst: Value(6),
                        src: Value(4),
                        e: Expr::Lit(1),
                    },
                ],
                tail: Link::Ends(vec![Value(6), Value(5)].into()),
            })],
        };
        let base = mk_module(&["x", "y"], vec![p_nonrec, p_rec], main);
        let guard = FlagGuard::new(&base).expect("base is park-safe");
        assert!(!guard.recursive_reached[0]);
        assert!(guard.recursive_reached[1]);

        let mut main_ok = base.clone();
        Arc::make_mut(&mut main_ok.main.blocks[0]).body[3] = Instr::Update {
            op: UpdateOp::Add,
            dst: Value(6),
            src: Value(4),
            e: Expr::Lit(2),
        };
        assert_eq!(
            guard.allows(&wf::check(&main_ok).unwrap(), Place::Main),
            flags_kept(&base, &main_ok)
        );
        assert!(flags_kept(&base, &main_ok));

        let mut main_bad = base.clone();
        Arc::make_mut(&mut main_bad.main.blocks[0]).body.insert(
            1,
            Instr::Update {
                op: UpdateOp::Xor,
                dst: Value(7),
                src: Value(1),
                e: Expr::Val(Value(2)),
            },
        );
        Arc::make_mut(&mut main_bad.main.blocks[0]).body[3] = Instr::Call {
            dir: Dir::Forward,
            proc: 0,
            args: vec![Value(3), Value(7)].into(),
            results: vec![Value(4), Value(5)].into(),
        };
        assert_eq!(
            guard.allows(&wf::check(&main_bad).unwrap(), Place::Main),
            flags_kept(&base, &main_bad)
        );
        assert!(!flags_kept(&base, &main_bad));

        let mut proc_ok = base.clone();
        Arc::make_mut(&mut proc_ok.procs[0].blocks[0]).body[0] = Instr::Update {
            op: UpdateOp::Xor,
            dst: Value(2),
            src: Value(0),
            e: Expr::Val(Value(1)),
        };
        assert_eq!(
            guard.allows(&wf::check(&proc_ok).unwrap(), Place::Proc(0)),
            flags_kept(&base, &proc_ok)
        );
        assert!(flags_kept(&base, &proc_ok));

        let mut proc_bad = base.clone();
        Arc::make_mut(&mut proc_bad.procs[0].blocks[0]).body[0] = Instr::Update {
            op: UpdateOp::Add,
            dst: Value(2),
            src: Value(1),
            e: Expr::Val(Value(0)),
        };
        Arc::make_mut(&mut proc_bad.procs[0].blocks[0]).tail =
            Link::Ends(vec![Value(0), Value(2)].into());
        assert_eq!(
            guard.allows(&wf::check(&proc_bad).unwrap(), Place::Proc(0)),
            flags_kept(&base, &proc_bad)
        );
        assert!(!flags_kept(&base, &proc_bad));

        let mut rec_ok = base.clone();
        Arc::make_mut(&mut rec_ok.procs[1].blocks[0])
            .body
            .push(Instr::Update {
                op: UpdateOp::Add,
                dst: Value(4),
                src: Value(2),
                e: Expr::Lit(1),
            });
        Arc::make_mut(&mut rec_ok.procs[1].blocks[0]).tail =
            Link::Ends(vec![Value(4), Value(3)].into());
        let _ = Label(0);
        assert_eq!(
            guard.allows(&wf::check(&rec_ok).unwrap(), Place::Proc(1)),
            flags_kept(&base, &rec_ok)
        );
    }
}
