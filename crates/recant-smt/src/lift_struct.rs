//! The structural lift check (#178, #180): a lifted program is checked
//! against this crate's own LLVM reading ([`crate::llvm_ir`]) with no
//! solver; each rule instance it uses is a lemma ([`crate::lift_rules`]).
//! Loops: in place ([`crate::lift_loop`]), and unrolled by the lifter's
//! statement, which the check unrolls itself ([`crate::llvm_unroll`]; the
//! marks, stops and bound: [`crate::lift_marks`]). Trusted code, pinned by
//! the `lift_checker` and `lift_loops` tests.
//!
//! **Its parts.** This file: the entry, the whole program's form and the
//! certificate. `lift_struct_erase`: a closed-form erase in place of
//! `inv(C)` (#762). `lift_struct_path`: the walk's state, the reads of a path's
//! values, and the copies of an edge. `lift_struct_match`: each
//! instruction's rule match. `lift_struct_update`: the straight-line
//! updates in place. `lift_struct_region`: the walk of the control
//! flow (branches, in-place loops, unrolled iterations' marks, the return).
//!
//! **What it checks.** The program is one procedure, `C; out op= r;
//! inv(C)` (`op` is `^` or `+` on each zero output word, or `out ^=
//! m[base + bounded(idx)]` for a forwarded read-only run-time load, #683),
//! with `inv` core.bend's (written here again, apart from the lifter). `C`
//! is walked in step with the function's control flow from the entry:
//! - each instruction (`llvm.assume` aside, a precondition of the
//!   reading) is matched to its rule; the rule the lifter cites must be
//!   that rule; its statement must be exactly the rule's template on the
//!   operands' variables, into the value's own ancilla (a division: its
//!   steps on distinct scratch ancillas, the copy, the steps undone), or
//!   an update in place of the variable that holds an operand, by the
//!   rule's update lemma (`lift_struct_update`, #258);
//! - each edge into a block copies each phi's incoming value into the
//!   phi's ancilla (a 0 incoming value: no copy, the ancilla is 0);
//! - a conditional branch is `if c then T else F fi c` on the condition's
//!   read; each arm is the edge's copies and the blocks up to the branch's
//!   immediate post-dominator, computed here;
//! - the return is at the top level, and `r` is its operand's read.
//!
//! On each path every ancilla is written from 0 (`^=`) at most once, and
//! after that only by updates in place, each of which makes the variable
//! hold the updated value; a statement reads a value only from the
//! variable that holds it now (a read after the variable's update is
//! refused). So each read gets its value's word: by each lemma, the
//! reading's bits zero-extended. The branch takes LLVM's arm (a poison
//! condition is undefined behaviour, a precondition of the reading) and
//! no arm changes a variable its condition reads, so `fi c` holds. `out`
//! gets the result; `C` neither reads nor writes `out`, so `inv(C)`
//! (core's inverse theorem, whatever `C` writes) gives back the inputs and
//! every ancilla 0.
//!
//! **Stores at a run-time index** (#403, `crate::lift_store`): `C` starts
//! with the fill of each written array's shadow, each store is the
//! template `h ^= v; h <=> m[base + x]` into a fresh history word, and a
//! written array's result words are copied from its shadow. The memory
//! relation (`crate::lift_store`) gives each load of a written array its
//! word; `inv(C)` gives the memory back by the same inverse theorem.
//!
//! **Trusted beyond these files.** The lowering to R-MIR: the module must
//! equal `recant_mir::lower` of the program (the `lower` certificates
//! prove the lowering against core.bend).

use crate::cert::{Certificate, Claim};
use crate::lift_cfg::{defined, inv, ipdoms};
pub use crate::lift_struct_match::{CtpopPair, ctpop_lemma, ctpop_pair};
use crate::lift_struct_path::{Loc, Path, St};
use crate::llvm_ir::Func;
use crate::llvm_unroll::label;
use recant_ast::ast::{Expr, Stmt, StmtKind};
use recant_ast::span::Span;
use recant_lift::ops;
use recant_lift::{Contract, Lifted};
use std::collections::{HashMap, HashSet};

/// What a check found.
#[derive(Clone, Debug, Default)]
pub struct Found {
    /// The lemmas of the rule instances, one per distinct query.
    pub lemmas: Vec<Certificate>,
    /// Rule instances matched (each emission, with tail duplication).
    pub instances: usize,
    /// The division chains matched, each with its instance's lemmas
    /// ([`crate::rmir_div`]).
    pub chains: Vec<crate::rmir_div::Chain>,
    /// Whether a chain has fewer steps than its width (#797,
    /// [`crate::lift_div::chosen`]).
    pub has_short_div: bool,
    /// Each call site matched: its callee, its value's ancilla and what
    /// it was checked against ([`crate::lift_call`], #1026).
    pub(crate) calls: Vec<(String, String, crate::lift_call::Site)>,
    /// The planned two-word and four-word groups ([`crate::rmir_wide_plan`])
    /// and each
    /// walk of one ([`crate::lift_struct_wide`], #1227).
    pub(crate) wide: (
        Vec<Option<crate::rmir_wide_plan::Part>>,
        Vec<crate::lift_struct_wide::Site>,
    ),
}

/// Check the lifted `l` against `f` (the reading of the same function):
/// the lemmas it rests on, or why it is refused.
pub fn check(f: &Func, l: &Lifted) -> Result<Found, String> {
    check_in(f, l, &f.callees)
}

/// [`check`], each callee's reading in `table` (`crate::lift_call`).
pub(crate) fn check_in(f: &Func, l: &Lifted, table: &[Func]) -> Result<Found, String> {
    // the loops the lifter states it unrolled, unrolled by the checker;
    // the bound by steps where stated (`crate::lift_steps`)
    let mut found = check_unrolled_in(&crate::llvm_unroll::by(f, &l.unrolled)?, l, table)?;
    crate::lift_steps::attach(f, &l.unrolled, &mut found.lemmas);
    // two-word `i64` and four-word `i128` group lemmas
    found.lemmas.extend(crate::lift_two64::lemmas(f)?);
    found.lemmas.extend(crate::lift_wide128::lemmas(&f.wide)?);
    Ok(found)
}

/// [`check`] on `f` already unrolled as `l` states.
pub fn check_unrolled(f: &Func, l: &Lifted) -> Result<Found, String> {
    check_unrolled_in(f, l, &f.callees)
}

/// [`check_unrolled`], each callee's reading in `table`.
fn check_unrolled_in(f: &Func, l: &Lifted, table: &[Func]) -> Result<Found, String> {
    let placed = crate::llvm_store_loop::placed(f)?;
    let f = &placed;
    let store_loops = crate::llvm_store_loop::read(f)?;
    let back: Vec<_> = store_loops.iter().map(|s| (s.latch, s.header)).collect();
    // each use at its definition's width (`crate::lift_struct_widths`)
    crate::lift_struct_widths::check(f)?;
    let widths: Vec<u32> = f.params.iter().map(|p| p.width.min(32)).collect();
    if widths != l.inputs || f.rets != l.out_widths || f.params.iter().any(|p| !p.noundef) {
        return Err("the signature is not the function's".into());
    }
    crate::llvm_panic::all_stated(f, l)?;
    crate::llvm_slice::all_stated(f, &l.slices)?;
    let bounds = crate::llvm_slice::bounds(f)?;
    let index: HashMap<&str, usize> = f
        .blocks
        .iter()
        .enumerate()
        .map(|(i, b)| (b.label.as_str(), i))
        .collect();
    let ipdom = ipdoms(f, &index, &back)?;
    // the callees, their procedures and variables (`crate::lift_call`)
    let (sites, call_lemmas, own_n) = crate::lift_call::procs(f, l, table)?;
    let main = l.program.procs.last().ok_or("no procedure")?;
    let n = l.inputs.len();
    let vars: Vec<&str> = l.program.vars.iter().map(|v| v.text.as_str()).collect();
    let k = match l.contract {
        Contract::Copy => f.rets.len(),
        Contract::Consume => 0,
    };
    let outs = vars.get(n..n + k).ok_or("no output variables")?;
    let mut st = St {
        f,
        l,
        index,
        ipdom,
        ancillas: (vars.get(n + k..own_n).unwrap_or_default())
            .iter()
            .map(|v| v.to_string())
            .collect(),
        scratch: HashSet::new(),
        value_vars: defined(f)
            .filter_map(|n| l.values.get(n).cloned())
            .collect(),
        lemmas: (call_lemmas.into_iter())
            .map(|c| (c.query.clone(), c))
            .collect(),
        instances: 0,
        pure_nodes: 0,
        chains: Vec::new(),
        div_bounds: crate::llvm_div_bound::table(f),
        vars: vars.clone(),
        met: Vec::new(),
        bounds,
        marks: l
            .unrolled
            .iter()
            .flat_map(|u| (0..u.times).map(|j| (label(&u.block, j), (u.block.clone(), j))))
            .collect(),
        seen: Vec::new(),
        sites,
        calls: Vec::new(),
        wide: crate::lift_struct_wide::Wide::new(crate::rmir_wide_plan::parts(f)),
        store_loops: store_loops.into_iter().map(|s| (s.header, s)).collect(),
        pass: None,
    };
    let inputs = || f.params.iter().zip(&vars);
    let mut p = Path {
        env: inputs()
            .map(|(q, v)| (q.name.clone(), Loc::Var(v.to_string())))
            .collect(),
        cur: HashMap::new(),
        written: HashSet::new(),
        held: inputs()
            .map(|(q, v)| (v.to_string(), q.name.clone()))
            .collect(),
        facts: Vec::new(),
        stopped: false,
    };
    let body = &bare(&main.body);
    // a written array's shadow filled first (`crate::lift_store`)
    let mut at = crate::lift_store::fill(f, &vars, &mut p, body)?;
    st.history_fill(&mut p, body, &mut at)?;
    let ret = st
        .region(&mut p, 0, None, body, &mut at)?
        .ok_or("no return")?;
    if !l.unrolled.is_empty() && st.store_loops.is_empty() {
        // the in-place shift loops summarized (`crate::llvm_summary`)
        let c = crate::lift_marks::bound(&crate::llvm_summary::summarized(f), &f.name)?;
        st.lemmas.insert(c.query.clone(), c);
    }
    let c = &body[..at];
    match l.contract {
        Contract::Copy => {
            let want: Vec<usize> = (n..n + k).collect();
            if l.outputs != want {
                return Err(format!(
                    "the outputs {:?} are not variables {want:?}",
                    l.outputs
                ));
            }
            // a written array's result words from its shadow
            let copies = crate::lift_store::copies(f, outs, &ret)?;
            let got_copies = body
                .get(at..at + k)
                .ok_or("the copies of the result words into the outputs are not there")?;
            let copy_matches = |got: &Stmt, want: &Stmt| -> bool {
                if got == want {
                    return true;
                }
                let (
                    StmtKind::Update {
                        op: recant_ast::ast::UpdateOp::Add,
                        x: gx,
                        e: ge,
                    },
                    StmtKind::Update {
                        op: recant_ast::ast::UpdateOp::Xor,
                        x: wx,
                        e: we,
                    },
                ) = (&got.kind, &want.kind)
                else {
                    return false;
                };
                gx == wx && ge == we
            };
            if got_copies.len() != copies.len()
                || !got_copies
                    .iter()
                    .zip(&copies)
                    .all(|(g, w)| copy_matches(g, w))
            {
                return Err("the copies of the result words into the outputs are not there".into());
            }
            // a closed-form erase by its own rules (`crate::lift_struct_erase`)
            if l.erased {
                crate::lift_struct_erase::check(&mut st, (n, k), c, got_copies, &body[at + k..])?;
            } else if body[at + k..] != inv(c)?[..] {
                return Err("the uncompute half is not the compute half inverted".into());
            }
            for out in outs {
                let reads_out = |e: &Expr| ops::reads(e, out);
                if mentions(c, out, &reads_out) {
                    return Err(format!("the compute half reads or writes `{out}`"));
                }
            }
        }
        Contract::Consume if l.erased => {
            return Err("an erased program under the consuming contract".into());
        }
        Contract::Consume if f.memory.as_ref().is_some_and(|m| m.written()) => {
            return Err("a written array under the consuming contract".into());
        }
        Contract::Consume => crate::lift_struct_consume::check(f, l, &vars, (&body[at..], &ret))?,
    }
    st.met.sort_unstable();
    if st.met != (0..l.headers.len()).collect::<Vec<_>>() {
        return Err(format!(
            "the loops met are headers {:?} of the {} stated",
            st.met,
            l.headers.len()
        ));
    }
    let lowered = recant_mir::lower::lower(&l.program).map_err(|d| format!("{d:?}"))?;
    if lowered != l.module {
        return Err("the module is not the program lowered".into());
    }
    Ok(Found {
        lemmas: st.lemmas.into_values().collect(),
        instances: st.instances,
        has_short_div: st.chains.iter().any(|c| c.bits < c.width),
        chains: st.chains,
        calls: st.calls,
        wide: (st.wide.parts, st.wide.sites),
    })
}

/// `body` without positions: the spans the lifter puts on its statements
/// and their conditions (recant-lift's `position`) are metadata that no
/// lowering reads, so the check compares statements without them.
pub(crate) fn bare(body: &[Stmt]) -> Vec<Stmt> {
    let e = |x: &Expr| Expr {
        span: Span::default(),
        ..x.clone()
    };
    let one = |s: &Stmt| {
        let kind = match &s.kind {
            StmtKind::If { c, t, f, d } => StmtKind::If {
                c: e(c),
                t: bare(t),
                f: bare(f),
                d: e(d),
            },
            StmtKind::Loop { a, b, r, c } => StmtKind::Loop {
                a: e(a),
                b: bare(b),
                r: bare(r),
                c: e(c),
            },
            k => k.clone(),
        };
        Stmt {
            kind,
            span: Span::default(),
        }
    };
    body.iter().map(one).collect()
}

/// Does a statement of `body` write `x`, or read it (`reads`)?
pub(crate) fn mentions(body: &[Stmt], x: &str, reads: &dyn Fn(&Expr) -> bool) -> bool {
    body.iter().any(|s| match &s.kind {
        StmtKind::Update { x: y, e, .. } => y.text == x || reads(e),
        StmtKind::If { c, t, f, d } => {
            reads(c) || reads(d) || mentions(t, x, reads) || mentions(f, x, reads)
        }
        StmtKind::Loop { a, b, r, c } => {
            reads(a) || reads(c) || mentions(b, x, reads) || mentions(r, x, reads)
        }
        StmtKind::Swap(a, b) => a.text == x || b.text == x,
        StmtKind::Mem { x: y, e, .. } => y.text == x || reads(e),
        StmtKind::Park { x: y, .. } | StmtKind::Wake { x: y, .. } | StmtKind::Burn(y) => {
            y.text == x
        }
        _ => false,
    })
}

/// The structural lift certificate: its query holds no claim of its own
/// (premises `true`, claim `true`), so it is proved exactly when each of
/// its rule lemmas is.
pub fn certificate(f: &Func, l: &Lifted, name: &str) -> Result<Certificate, String> {
    let found = check(f, l).map_err(|e| format!("{name}: {e}"))?;
    Ok(certificate_from(found, name, ""))
}

pub(crate) fn certificate_from(found: Found, name: &str, prefix: &str) -> Certificate {
    Certificate {
        claim: Claim::LiftStruct,
        name: name.to_string(),
        query: format!(
            "{prefix}; recant-smt structural lift certificate: proved when its rule lemmas are\n(check-sat)\n(reset)\n(assert false)\n(check-sat)\n"
        ),
        inputs: Vec::new(),
        lemmas: found.lemmas,
        refine: None,
    }
}
