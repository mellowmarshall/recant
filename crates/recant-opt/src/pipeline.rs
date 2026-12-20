//! The passes of `recant ... --opt`, in order: the e-graph pass over
//! update operands (`crate::updates`, issue #152), then the linear-region
//! pass (`crate::pass`, issue #150). Each keeps a rewrite only when the
//! module's cost drops, and only when the caller's check takes it.
//!
//! **Why this order.** The e-graph turns some nonlinear operands into
//! linear ones (`x * 4` into `x << 2`, the lifter's `|` of disjoint words
//! into `^`), so the linear pass, run after it, sees longer linear
//! regions. The linear pass's own output is already in the forms the
//! e-graph prefers (`^` of shifted, masked words), so running the e-graph
//! again after it finds nothing more on the real programs (issue #152's
//! results).
//!
//! **Park flags.** Neither pass models them: the e-graph's sample check
//! runs each update alone from live start words, and a linear region is a
//! GF(2) form of words. So a rewrite could delete a read of a parked value
//! (`a += b ^ b` to nothing), and with it the run's `SParked` stop (#319),
//! or add one. A module with a park-flag instruction ([`Instr::Flag`]:
//! `park`, `wake`, `burn`) is rewritten only when the park-flag check
//! (`recant_mir::park::check`, over the whole module, calls and inverses
//! included) finds no fault in it ([`parks_safe`], which each pass asks
//! at its start on the pipeline's entry; each pass's own entries still
//! give such a module back as it is), and each candidate is kept only
//! when the check finds none in it either and it has the same park flags
//! at every barrier ([`flags_kept`], #1049: procedure summaries, and in
//! `main` each block's entry, end, flag instructions and calls). Such a
//! module never stops with `SParked` from a store with every variable
//! live, before or after, so every value an update reads is live and its
//! word is what the passes model. A flag instruction ends a linear region
//! (`crate::region`) and is no update of the e-graph pass, whose rewrites
//! read only values the update's operand reads and carry no fact from one
//! instruction to the next; the linear pass's zero bits hold only for a
//! head value, which no flag instruction leaves. So the passes rewrite the
//! straight-line code between flags and leave the flags as they are. A
//! module the check refuses is given back as it is. With the solver,
//! `--opt` proves each rewrite of such a module by the `rewrite`
//! certificate with park flags and memory, forward and backward
//! (`recant_smt::rewrite_cert`, #1049).

use crate::fold;
use crate::pass::{self, Rewrite};
use crate::pebble::{self, PebbleCost};
use crate::updates::{self, Saturated};
use recant_mir::ir::{Expr, Instr, Module};
use recant_mir::{park, wf};

/// What the passes did.
#[derive(Clone, Debug, Default)]
pub struct Report {
    /// The e-graph pass, per update.
    pub updates: Vec<Saturated>,
    /// Accepted block-local fold/cancel rewrites.
    pub folds: usize,
    /// The linear-region pass, per region.
    pub regions: Vec<Rewrite>,
    /// Why the passes gave the whole module back as it is (`None`: they ran).
    pub skipped: Option<Skip>,
}

/// Why the passes give a whole module back as it is (#2208).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Skip {
    /// An expression can assert: a division or remainder
    /// ([`Expr::can_assert`]).
    CanAssert,
    /// Every block holds I/O or an asserting expression and none asserts
    /// ([`Module::has_io`]).
    Io,
    /// The module tracks charge, and it is not well formed or the
    /// park-flag check finds a fault in it.
    ParkCheck,
}

/// Both passes, keeping a rewrite only when `accept` takes it (given the
/// module it rewrites and the candidate module).
pub fn optimize_checked(
    m: &Module,
    accept: &mut dyn FnMut(&Module, &Module) -> bool,
) -> (Module, Report) {
    both(m, &[], accept)
}

/// Both passes under `main`'s entry contract `zero` (bit `r` of variable
/// `s` is 0 when `main` starts wherever `zero[s]` has bit `r`): the
/// e-graph pass as always (each rewrite right from every entry), then the
/// linear pass under the contract (`crate::pass::optimize_under`), whose
/// rewrites are right on the starts that meet it only. The caller proves
/// the program under the same contract (a lifted program: the `lift`
/// certificate, from the lifter's start store). Not used by `recant ...
/// --opt`.
pub fn optimize_under(m: &Module, zero: &[u32]) -> (Module, Report) {
    both(m, zero, &mut |_, _| true)
}

/// Both passes, the linear one under `zero` (empty: none), keeping a
/// rewrite only when `accept` takes it; a module with flags is rewritten
/// only while the park-flag check finds no fault ([`parks_safe`]).
fn both(
    m: &Module,
    zero: &[u32],
    accept: &mut dyn FnMut(&Module, &Module) -> bool,
) -> (Module, Report) {
    let skip = |why| {
        let report = Report {
            skipped: Some(why),
            ..Report::default()
        };
        (m.clone(), report)
    };
    let mut has_block = false;
    let mut has_eligible = false;
    for b in m.procs.iter().chain([&m.main]).flat_map(|p| &p.blocks) {
        has_block = true;
        if !block_skips(b) {
            has_eligible = true;
            break;
        }
    }
    if has_block && !has_eligible {
        if m.any_expr(Expr::can_assert) {
            return skip(Skip::CanAssert);
        }
        if m.has_io() {
            return skip(Skip::Io);
        }
        return skip(Skip::ParkCheck);
    }
    let guard = if tracks_charge(m) {
        let Some(g) = FlagGuard::new(m) else {
            return skip(Skip::ParkCheck);
        };
        Some(g)
    } else {
        None
    };
    let (a, updates) = updates::optimize_parked(m, guard.as_ref(), accept);
    let (b, regions) = pass::optimize_parked(&a, zero, guard.as_ref(), &mut |before, c| {
        accept(before, &c.module)
    });
    let (c, folds) = fold::optimize_parked(&b, guard.as_ref(), accept);
    (
        c,
        Report {
            updates,
            folds,
            regions,
            skipped: None,
        },
    )
}

/// May the passes rewrite `m`, or keep `m` as a candidate (module doc)?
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

/// The flags at the barriers of each block of `main` (`None`: one the
/// run does not reach), in store order.
type Barriers = Vec<Option<Vec<Vec<park::Flag>>>>;

/// The barrier flags of [`flags_kept`], or `None` when `m` is not well
/// formed or the park-flag check finds a fault.
fn barriers(m: &Module) -> Option<(park::Sums, Barriers)> {
    park::barriers_main(&wf::check(m).ok()?).ok()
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

pub(crate) fn block_skips(b: &recant_mir::ir::Block) -> bool {
    b.body.iter().any(|i| match i {
        Instr::Flag { op, .. } if op.is_io() => true,
        Instr::Update { e, .. } | Instr::Mem { addr: e, .. } => e.can_assert(),
        _ => false,
    }) || [&b.head, &b.tail]
        .into_iter()
        .any(|l| matches!(l, recant_mir::ir::Link::Fork(f) if f.cond.can_assert()))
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

/// Both passes, with no check but their own.
pub fn optimize(m: &Module) -> (Module, Report) {
    optimize_checked(m, &mut |_, _| true)
}

/// The pebble step of `--opt-pebble` (#2008), after the passes: `m` with
/// each clean ancilla of `main` uncomputed or burned as [`pebble::pebble`]
/// chooses under `main`'s entry contract `zero`, kept only when every price
/// of `prices` makes the same choice and `keep` takes it; else `m`.
pub fn pebble_step(
    m: &Module,
    zero: &[u32],
    prices: &[PebbleCost],
    keep: &mut dyn FnMut(&Module, &Module) -> bool,
) -> Module {
    if m.has_io() || m.any_expr(Expr::can_assert) {
        return m.clone();
    }
    let mut chosen = prices.iter().map(|p| pebble::pebble(m, zero, p).0);
    match chosen.next() {
        Some(first) if first != *m && chosen.all(|o| o == first) && keep(m, &first) => first,
        _ => m.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pass::Place;
    use recant_mir::ir::{BinOp, Block, Dir, Expr, FlagOp, Label, Link, Proc, UpdateOp, Value};
    use std::sync::Arc;

    fn mk_module(vars: &[&str], procs: Vec<Proc>, main: Proc) -> Module {
        Module {
            vars: vars.iter().map(|s| (*s).to_owned()).collect(),
            procs,
            main,
        }
    }

    #[test]
    fn the_report_names_why_a_whole_module_is_skipped() {
        let main = |ins: Instr| Proc {
            name: "main".into(),
            borrowed: vec![],
            blocks: vec![Arc::new(Block {
                head: Link::Ends(vec![Value(0), Value(1)].into()),
                body: vec![ins],
                tail: Link::Ends(vec![Value(2), Value(1)].into()),
            })],
        };
        let div = Instr::Update {
            op: UpdateOp::Add,
            dst: Value(2),
            src: Value(0),
            e: Expr::Bin(
                BinOp::Div,
                Box::new(Expr::Val(Value(1))),
                Box::new(Expr::Lit(3)),
            ),
        };
        let out = Instr::Flag {
            op: FlagOp::OutCommit,
            dst: Value(2),
            src: Value(0),
        };
        let add = Instr::Update {
            op: UpdateOp::Add,
            dst: Value(2),
            src: Value(0),
            e: Expr::Val(Value(1)),
        };
        for (ins, want) in [
            (div, Some(Skip::CanAssert)),
            (out, Some(Skip::Io)),
            (add, None),
        ] {
            let m = mk_module(&["x", "y"], vec![], main(ins));
            let (kept, report) = optimize(&m);
            assert_eq!(report.skipped, want);
            if want.is_some() {
                assert_eq!(kept, m);
            }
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

        // Valid rewrite in main: x += 1 -> x += 2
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

        // Invalid rewrite in main: touch parked Value(2) before wake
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

        // Valid rewrite in non-recursive proc 0 (keeps summary & borrow)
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

        // Invalid rewrite in non-recursive proc 0 (writes borrowed slot 1)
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

        // Rewrite in recursive proc 1 (falls back to full barriers_main)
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

    #[test]
    fn mixed_io_and_can_assert_modules_optimize_only_eligible_blocks() {
        let io_block = Arc::new(Block {
            head: Link::Ends(vec![Value(0), Value(1)].into()),
            body: vec![
                Instr::Flag {
                    op: FlagOp::InExch,
                    dst: Value(2),
                    src: Value(0),
                },
                Instr::Update {
                    op: UpdateOp::Xor,
                    dst: Value(3),
                    src: Value(2),
                    e: Expr::Lit(0),
                },
            ],
            tail: Link::Jump(Label(0), vec![Value(3), Value(1)].into()),
        });
        let pure_block = Arc::new(Block {
            head: Link::Jump(Label(0), vec![Value(4), Value(5)].into()),
            body: vec![Instr::Update {
                op: UpdateOp::Xor,
                dst: Value(6),
                src: Value(4),
                e: Expr::Lit(0),
            }],
            tail: Link::Ends(vec![Value(6), Value(5)].into()),
        });
        let io_mod = mk_module(
            &["x", "y"],
            vec![],
            Proc {
                name: "main".into(),
                borrowed: vec![],
                blocks: vec![Arc::clone(&io_block), Arc::clone(&pure_block)],
            },
        );
        let (kept_io, rep_io) = optimize(&io_mod);
        assert_eq!(rep_io.skipped, None);
        assert_eq!(kept_io.main.blocks[0], io_block);
        assert_ne!(kept_io.main.blocks[1], pure_block);
        assert!(kept_io.main.blocks[1].body.is_empty());

        let div_block = Arc::new(Block {
            head: Link::Ends(vec![Value(0), Value(1)].into()),
            body: vec![
                Instr::Update {
                    op: UpdateOp::Add,
                    dst: Value(2),
                    src: Value(0),
                    e: Expr::Bin(
                        BinOp::Div,
                        Box::new(Expr::Val(Value(1))),
                        Box::new(Expr::Lit(3)),
                    ),
                },
                Instr::Update {
                    op: UpdateOp::Xor,
                    dst: Value(3),
                    src: Value(2),
                    e: Expr::Lit(0),
                },
            ],
            tail: Link::Jump(Label(0), vec![Value(3), Value(1)].into()),
        });
        let div_mod = mk_module(
            &["x", "y"],
            vec![],
            Proc {
                name: "main".into(),
                borrowed: vec![],
                blocks: vec![Arc::clone(&div_block), Arc::clone(&pure_block)],
            },
        );
        let (kept_div, rep_div) = optimize(&div_mod);
        assert_eq!(rep_div.skipped, None);
        assert_eq!(kept_div.main.blocks[0], div_block);
        assert_ne!(kept_div.main.blocks[1], pure_block);
        assert!(kept_div.main.blocks[1].body.is_empty());

        let (pass_div, _) = pass::optimize_under(&div_mod, &[]);
        assert_eq!(pass_div.main.blocks[0], div_block);

        let fork_div_block = Arc::new(Block {
            head: Link::Ends(vec![Value(0), Value(1)].into()),
            body: vec![Instr::Update {
                op: UpdateOp::Xor,
                dst: Value(2),
                src: Value(0),
                e: Expr::Lit(0),
            }],
            tail: Link::Fork(recant_mir::ir::Fork {
                region: recant_mir::ir::Region::If,
                cond: Expr::Bin(
                    BinOp::Div,
                    Box::new(Expr::Val(Value(1))),
                    Box::new(Expr::Lit(3)),
                ),
                labels: [Label(0), Label(1)],
                values: vec![Value(2), Value(1)].into(),
            }),
        });
        let fork_pure = Arc::new(Block {
            head: Link::Jump(Label(0), vec![Value(3), Value(4)].into()),
            body: vec![Instr::Update {
                op: UpdateOp::Xor,
                dst: Value(5),
                src: Value(3),
                e: Expr::Lit(0),
            }],
            tail: Link::Jump(Label(2), vec![Value(5), Value(4)].into()),
        });
        let fork_else = Arc::new(Block {
            head: Link::Jump(Label(1), vec![Value(6), Value(7)].into()),
            body: vec![],
            tail: Link::Jump(Label(3), vec![Value(6), Value(7)].into()),
        });
        let fork_join = Arc::new(Block {
            head: Link::Fork(recant_mir::ir::Fork {
                region: recant_mir::ir::Region::If,
                cond: Expr::Bin(
                    BinOp::Div,
                    Box::new(Expr::Val(Value(9))),
                    Box::new(Expr::Lit(3)),
                ),
                labels: [Label(2), Label(3)],
                values: vec![Value(8), Value(9)].into(),
            }),
            body: vec![Instr::Update {
                op: UpdateOp::Xor,
                dst: Value(10),
                src: Value(8),
                e: Expr::Lit(0),
            }],
            tail: Link::Ends(vec![Value(10), Value(9)].into()),
        });
        let fork_mod = mk_module(
            &["x", "y"],
            vec![],
            Proc {
                name: "main".into(),
                borrowed: vec![],
                blocks: vec![
                    Arc::clone(&fork_div_block),
                    Arc::clone(&fork_pure),
                    Arc::clone(&fork_else),
                    Arc::clone(&fork_join),
                ],
            },
        );
        let (kept_fork, rep_fork) = optimize(&fork_mod);
        assert_eq!(rep_fork.skipped, None);
        assert_eq!(kept_fork.main.blocks[0], fork_div_block);
        assert!(kept_fork.main.blocks[1].body.is_empty());
        assert_eq!(kept_fork.main.blocks[3], fork_join);
    }
}
