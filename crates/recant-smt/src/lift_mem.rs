//! The `lift-mem` certificate (#360, inlined #679, store-through #685): a
//! lifted function that touches arrays (`recant_lift::wrap`) against the
//! checker's reading of its memory ([`crate::llvm_mem`]).
//!
//! The lifted function is two programs: the scalar program
//! ([`Lifted::module`]), whose inputs are the integer parameters and the
//! words the function touches and whose results are its returned words
//! and the words it stores, and the wrapped program, whose `main` is either:
//! - Classic: `<load moves>; C'; <store moves>` with the scalar program's
//!   variables; or
//! - Store-through (#685, `Contract::Copy`, no `#387` written arrays, `>= 2`
//!   stored words): `<load moves>; C; copy_rets; <stream>; inv(C)` where the
//!   `stored_count - 1` extra stored-output variables are omitted from
//!   `w.program.vars` and `<stream>` computes and exchanges every stored word
//!   into its cleared data word through the single remaining scratch variable.
//!
//! The scalar program is certified against the checker's scalar reading of
//! the function (the `lift`, `lift-sim` and structural certificates). Without
//! a run-time load they encode words alone and refuse a memory instruction;
//! with one, the scalar program reads memory by MXOR only and leaves it as
//! found; with a run-time store, it exchanges with the shadows and restores
//! them. This certificate proves the rest:
//!
//! - **The layout and shape** ([`crate::lift_mem_shape::rules`], no solver):
//!   the lifter's arrays and touched words equal the checker's, both R-MIR
//!   modules equal `recant_mir::lower` of their syntax trees, and wrapped
//!   `main` matches either classic or store-through shape.
//! - **The moves** (the query, on R-MIR's own encoding with data memory,
//!   [`crate::rmir::encode_machine`]):
//!   1. `<load moves>` from integer inputs (zero-extended), all other vars 0,
//!      and any valid memory `M` (with `pre_word_*` and `pre_narrow_*`) ends
//!      without stopping, places `M[a_k]` in each touched word's input var,
//!      clears stored words `M[a_j]` to 0 (`cleared`), and leaves every other
//!      var and data word unchanged.
//!   2. In classic form, `<store moves>` from the scalar contract's end state
//!      and `cleared` moves each `r_j` into `M[a_j]` and zeroes its output var.
//!      In store-through form, from any symbolic intermediate store `mid`
//!      (with `l.outputs[rets..] = 0`, which `<load>; C; copy_rets` guarantees)
//!      and `cleared` (which `copy_rets` cannot mutate, as `lift_mem_shape`
//!      forbids `EXCH`/`Call`/`Uncall` in `copy_rets`), whenever the checker's
//!      reference `<copy_stored>; <save>` does not stop (asserted satisfiable
//!      in `premises`, and scoped solely as an implication antecedent on the
//!      stream sub-goal so `<load moves>` stays unconditional), `<stream>` does
//!      not stop either, produces the identical full memory array, leaves
//!      every kept variable equal to the reference, and every stored output
//!      variable (including the kept scratch variable) ends at 0 in the
//!      reference. Because `C` and `inv(C)` neither touch memory nor mention
//!      `l.outputs[rets..]`, moving the stores before `inv(C)` commutes with
//!      `inv(C)`, so the composed wrapped program has the exact same
//!      input-output semantics.
//!
//! **Poison.** Where an LLVM result word is poison the scalar certificates
//! waive it, so `r_j` is any word; the claim says only that the computed
//! stored word lands at `a_j`, which refines any poison store.

use crate::cert::{Certificate, Claim, LiftError, two_checks};
use crate::lift_mem_shape::{Shape, rules};
use crate::llvm_ir::Func;
use crate::machine::{self, Mem};
use crate::rmir::{self, Start, Target};
use crate::smtlib::{Script, Sort, and, app, eq, lit, not, zext};
use recant_ast::ast::{Expr, ExprKind, MemOp, Name, Procedure, Program, Stmt, StmtKind};
use recant_ast::check::MAIN;
use recant_ast::span::Span;
use recant_lift::{Contract, Lifted};
use recant_mir::ir::Dir;
use std::collections::HashSet;

/// The claim's added part for a narrow array read at a run-time index.
const NARROW_CLAIM: &str = "; from any data memory whose words of a narrow array read at a run-time index are below 2^w (pre_narrow_, the caller's zero-extended elements, beside pre_word_), the precondition the lift and lift-sim certificates assume";

/// The classic claim, for the query's comment.
const CLAIM: &str = "the load moves move each touched word M[a_k] into its input variable (each stored word's data word left 0, every other variable and data word unchanged), and the store moves, from the end the scalar program's contract gives, move each stored result r_j to its data word (its output variable left 0, every other variable and data word unchanged); neither stops";

/// The store-through claim, for the query's comment.
const STORE_THROUGH_CLAIM: &str = "the load moves move each touched word M[a_k] into its input variable (each stored word's data word left 0, every other variable and data word unchanged), and the store-through stream from any intermediate state with stored outputs zero matches <copy_stored>; <store moves> on every kept variable and the whole data memory without stopping";

/// Lower a straight-line slice of `main` statements as a standalone
/// single-procedure module so `lift-mem` proves each move slice modularly.
fn lower_slice(vars: &[Name], body: Vec<Stmt>) -> Result<recant_mir::ir::Module, String> {
    let prog = Program {
        vars: vars.to_vec(),
        procs: vec![Procedure {
            name: Name {
                text: MAIN.to_string(),
                span: Span::default(),
            },
            body,
            span: Span::default(),
        }],
        span: Span::default(),
    };
    recant_mir::lower::lower(&prog).map_err(|d| format!("{d:?}"))
}

fn exch_stmt(var: &Name, addr: u32) -> Stmt {
    Stmt {
        kind: StmtKind::Mem {
            op: MemOp::Exch,
            x: var.clone(),
            e: Expr {
                kind: ExprKind::Lit(addr),
                span: Span::default(),
            },
        },
        span: Span::default(),
    }
}

/// The `lift-mem` certificate of `l` against the reading `f`.
pub fn wrapper(f: &Func, l: &Lifted, name: &str) -> Result<Certificate, LiftError> {
    let refused = |m: String| LiftError::Refused(format!("{name}: {m}"));
    let placed = crate::llvm_store_loop::layout(f, &l.unrolled);
    let f = &placed;
    let shape = rules(f, l).map_err(refused)?;
    crate::cert_lift::io_rule(f, &crate::cert_lift::Io::of(l), l.module.vars.len())
        .map_err(refused)?;
    let (Some(m), Some(w)) = (&f.memory, &l.memory) else {
        return Err(refused("no arrays".into()));
    };
    recant_mir::wf::check(&w.module).map_err(|e| refused(format!("{e:?}")))?;
    let load_stmts = match &shape {
        Shape::Classic { load, .. } | Shape::StoreThrough { load, .. } => load.clone(),
    };
    let load_mod = lower_slice(&w.program.vars, load_stmts).map_err(refused)?;
    let load_checked = recant_mir::wf::check(&load_mod).map_err(|e| refused(format!("{e:?}")))?;
    let vars = w.module.vars.len();
    let scalars = f.params.len() - m.words.len();
    let rets = f.rets.len() - m.words.iter().filter(|x| x.stored).count();
    let mut s = Script::new();
    let array = "m";
    let narrow = crate::llvm_mem::narrow(f, array);
    let narrow_claim = match narrow.is_empty() {
        true => "",
        false => NARROW_CLAIM,
    };
    let claim_text = match shape {
        Shape::Classic { .. } => CLAIM,
        Shape::StoreThrough { .. } => STORE_THROUGH_CLAIM,
    };
    s.comment(&format!(
        "recant-smt lift-mem certificate: {name}\nclaim: {claim_text}{narrow_claim}\nthe first check-sat (the premises) must be sat, the second unsat"
    ));
    let mut inputs = Vec::new();
    let mut start = Vec::new();
    for (i, p) in f.params.iter().take(scalars).enumerate() {
        let x = s.declare(&format!("p{i}"), Sort::Bv(p.width));
        if let Some(sl) = f.slices.iter().find(|sl| sl.len == p.name) {
            s.assert_named(
                &format!("pre_slice_p{i}"),
                &app("bvule", &[&x, &lit(p.width, u64::from(sl.capacity))]),
            );
        }
        start.push(if p.width > 32 {
            crate::smtlib::extract(31, 0, &x)
        } else {
            zext(32 - p.width, &x)
        });
        inputs.push(x);
    }
    start.resize(vars, lit(32, 0));
    let array = s.declare(array, Sort::Mem);
    let size = lit(32, u64::from(m.msize));
    let at = |x: &crate::llvm_mem::Word| lit(32, u64::from(m.address(x)));
    let sel = |a: &str, x: &crate::llvm_mem::Word| app("select", &[a, &at(x)]);
    for (k, x) in m.words.iter().enumerate() {
        let v = s.declare(&format!("word_{k}"), Sort::Bv(32));
        s.assert(&eq(&v, &sel(&array, x)));
        inputs.push(v);
    }
    let mut pre = Vec::new();
    for (k, x) in m.words.iter().enumerate() {
        let wd = x.width;
        if wd < 32 {
            let lim = lit(32, 1u64 << wd);
            pre.push((
                format!("pre_word_{k}"),
                app("bvult", &[&sel(&array, x), &lim]),
            ));
        }
        if let Some(sl) = f
            .slices
            .iter()
            .find(|sl| sl.len == f.params[scalars + k].name)
        {
            pre.push((
                format!("pre_slice_word_{k}"),
                app(
                    "bvule",
                    &[&sel(&array, x), &lit(32, u64::from(sl.capacity))],
                ),
            ));
        }
    }
    pre.extend(narrow);
    let encoded = |e: rmir::EncodeError| refused(e.to_string());
    let live = vec![machine::live(); vars];
    let begin = Start {
        words: start.clone(),
        parks: live.clone(),
        mem: Mem {
            array: array.clone(),
            size: size.clone(),
        },
    };
    let ran = rmir::encode_machine(&mut s, &load_checked, Target::Main, Dir::Forward, &begin)
        .map_err(encoded)?;
    let ran_mem = ran.mem.clone().ok_or_else(|| refused("no memory".into()))?;
    let mut goal = vec![ran.ok.clone()];
    let mut core_start = start.clone();
    let mut cleared = array.clone();
    for (k, x) in m.words.iter().enumerate() {
        core_start[scalars + k] = sel(&array, x);
        if x.stored {
            cleared = app("store", &[&cleared, &at(x), &lit(32, 0)]);
        }
    }
    goal.extend(ran.store.iter().zip(&core_start).map(|(a, b)| eq(a, b)));
    goal.push(eq(&ran_mem, &cleared));

    let mut ref_ok_premise = None;
    match shape {
        Shape::Classic { save, .. } => {
            let store_mod = lower_slice(&w.program.vars, save).map_err(refused)?;
            let store_checked =
                recant_mir::wf::check(&store_mod).map_err(|e| refused(format!("{e:?}")))?;
            let r: Vec<String> = (0..f.rets.len())
                .map(|j| s.declare(&format!("result_{j}"), Sort::Bv(32)))
                .collect();
            let mut core_end: Vec<String> = match l.contract {
                Contract::Copy => {
                    let mut e = core_start.clone();
                    e.truncate(f.params.len());
                    e.resize(vars, lit(32, 0));
                    e
                }
                Contract::Consume => vec![lit(32, 0); vars],
            };
            for (j, o) in l.outputs.iter().enumerate() {
                core_end[*o] = r[j].clone();
            }
            let after = Start {
                words: core_end.clone(),
                parks: live,
                mem: Mem {
                    array: cleared.clone(),
                    size,
                },
            };
            let put =
                rmir::encode_machine(&mut s, &store_checked, Target::Main, Dir::Forward, &after)
                    .map_err(encoded)?;
            let put_mem = put.mem.clone().ok_or_else(|| refused("no memory".into()))?;
            goal.push(put.ok.clone());
            let mut end = core_end.clone();
            let mut fin = cleared;
            let stored = m.words.iter().filter(|x| x.stored);
            for (j, x) in stored.enumerate() {
                end[l.outputs[rets + j]] = lit(32, 0);
                fin = app("store", &[&fin, &at(x), &r[rets + j]]);
            }
            goal.extend(put.store.iter().zip(&end).map(|(a, b)| eq(a, b)));
            goal.push(eq(&put_mem, &fin));
        }
        Shape::StoreThrough {
            copy_stored,
            stream,
            dropped,
            ..
        } => {
            let mut ref_body = copy_stored;
            for (j, x) in m.words.iter().filter(|x| x.stored).enumerate() {
                let var = &l.program.vars[l.outputs[rets + j]];
                ref_body.push(exch_stmt(var, m.address(x)));
            }
            let ref_mod = lower_slice(&l.program.vars, ref_body).map_err(refused)?;
            let ref_checked =
                recant_mir::wf::check(&ref_mod).map_err(|e| refused(format!("{e:?}")))?;
            let stream_mod = lower_slice(&w.program.vars, stream).map_err(refused)?;
            let stream_checked =
                recant_mir::wf::check(&stream_mod).map_err(|e| refused(format!("{e:?}")))?;
            let l_vars = l.program.vars.len();
            let stored_set: HashSet<usize> = l.outputs[rets..].iter().copied().collect();
            let mut mid_l = Vec::with_capacity(l_vars);
            let mut mid_w = Vec::with_capacity(vars);
            let mut kept_map = Vec::with_capacity(vars);
            for i in 0..l_vars {
                let val = if stored_set.contains(&i) {
                    lit(32, 0)
                } else {
                    let v = s.declare(&format!("mid_{i}"), Sort::Bv(32));
                    inputs.push(v.clone());
                    v
                };
                if !dropped.contains(&i) {
                    mid_w.push(val.clone());
                    kept_map.push(i);
                }
                mid_l.push(val);
            }
            let ref_start = Start {
                words: mid_l,
                parks: vec![machine::live(); l_vars],
                mem: Mem {
                    array: cleared.clone(),
                    size: size.clone(),
                },
            };
            let ref_out =
                rmir::encode_machine(&mut s, &ref_checked, Target::Main, Dir::Forward, &ref_start)
                    .map_err(encoded)?;
            let ref_mem = ref_out
                .mem
                .clone()
                .ok_or_else(|| refused("no memory".into()))?;
            let stream_start = Start {
                words: mid_w,
                parks: live,
                mem: Mem {
                    array: cleared,
                    size,
                },
            };
            let got = rmir::encode_machine(
                &mut s,
                &stream_checked,
                Target::Main,
                Dir::Forward,
                &stream_start,
            )
            .map_err(encoded)?;
            let got_mem = got.mem.clone().ok_or_else(|| refused("no memory".into()))?;
            let mut stream_goal = vec![got.ok.clone()];
            for (wi, &li) in kept_map.iter().enumerate() {
                stream_goal.push(eq(&got.store[wi], &ref_out.store[li]));
            }
            for &si in &l.outputs[rets..] {
                stream_goal.push(eq(&ref_out.store[si], &lit(32, 0)));
            }
            stream_goal.push(eq(&got_mem, &ref_mem));
            goal.push(app("=>", &[&ref_out.ok, &and(&stream_goal)]));
            ref_ok_premise = Some(ref_out.ok);
        }
    }

    for (n, t) in &pre {
        s.assert_named(n, t);
    }
    let mut premises = s.clone();
    if let Some(ref_ok) = &ref_ok_premise {
        premises.assert_named("pre_ref_ok", ref_ok);
    }
    s.assert_named("lift_mem_differs", &not(&and(&goal)));
    Ok(Certificate {
        lemmas: Vec::new(),
        claim: Claim::LiftMem,
        name: name.to_string(),
        query: two_checks(&premises, &s),
        inputs,
        refine: None,
    })
}
