//! The `lift-mem` certificate (#360, inlined #679): a lifted function that
//! touches arrays (`recant_lift::wrap`) against the checker's reading of its
//! memory ([`crate::llvm_mem`]).
//!
//! The lifted function is two programs: the scalar program
//! ([`Lifted::module`]), whose inputs are the integer parameters and the
//! words the function touches and whose results are its returned words
//! and the words it stores, and the wrapped program, whose `main` is
//! `<load moves>; C'; <store moves>` with no helper procedures or calls.
//! The scalar program is
//! certified against the checker's scalar reading of the function (the
//! `lift`, `lift-sim` and structural certificates). Without a run-time
//! load they encode words alone and refuse a memory instruction, so a
//! scalar program they prove has none, and runs leave the data memory as
//! they find it; with one, the scalar program reads the memory by MXOR
//! only (below), and each of them shows it ends with the memory it found
//! (`lift` by its claim, `lift-sim` by its no-`EXCH` rule, the structural
//! check because no rule's statement is an `EXCH`); with a run-time store,
//! the program exchanges words with the shadows, and each of them shows
//! that it gives the memory back (`lift` by its claim, `lift-sim` by its
//! mirror from a free memory, the structural check by core law L1 and the
//! inverted half). This certificate
//! proves the rest:
//!
//! - **The layout** (checked here, no solver): the lifter's arrays
//!   (parameter, bytes, width, base) and touched words (array, element,
//!   stored) are the checker's, so each address is the one the checker
//!   reads for that word, inside its array and below `msize`.
//! - **The shape** (checked here): the wrapped program has `main` alone,
//!   its variables the scalar program's, and its `main` body is the
//!   checker-counted prefix of `Mem` load moves, then the scalar program's
//!   `main` statements, then the checker-counted suffix of `Mem` store
//!   moves; and both R-MIR modules are the lowering (`recant_mir::lower`)
//!   of their syntax trees, lowered again here. The lowering keeps a
//!   statement list's order (the `lower` certificates prove it against
//!   core.bend), so the run of `main` is the run of the load moves, then
//!   of the scalar program, then of the store moves.
//! - **The moves** (the query, on R-MIR's own encoding with the data
//!   memory, [`crate::rmir::encode_machine`], run on the lowered load and
//!   store slices). From the integer inputs
//!   (zero-extended), every other variable 0, any data memory `M` of
//!   size `msize` whose touched words are below `2^w` (the caller's
//!   elements, zero-extended: `pre_word_<k>`), the load moves end, with
//!   word `k`'s input variable (the checker's: the `k`-th after the
//!   integer inputs) holding `M[a_k]`, every other variable as it was, and
//!   the memory `M` with each stored word 0. Then from the end the scalar
//!   program's contract gives (under the copy contract: the inputs
//!   unchanged, any words `r_j` in the output variables, every ancilla 0;
//!   under the consuming contract: `r_j` in the output variables, every
//!   other variable 0), the store moves end with each stored word's
//!   result `r_j` at its address, every other data word as the load moves
//!   left it, and its output variable 0, every other variable unchanged.
//!
//! Composed, the wrapped program maps the arrays to the arrays with each
//! stored word replaced by the LLVM result word (the scalar certificates
//! give `r_j`, unless poison), and each returned word to its output.
//!
//! **Run-time loads and tables (#361).** A scalar program may also read
//! the data memory, with MXOR at a run-time index, where the checker's
//! reading has a run-time load (`crate::llvm_mem`, `Kind::Load`). Then the
//! lift certificate encodes it with the data memory, and proves that it
//! ends with the memory it started from, from any memory whose constant
//! tables hold their words. The layout check here covers the tables too:
//! each table's words are the checker's reading of the global's
//! initializer, at the checker's base. The checker's reading refuses a
//! store into a table or into an array read at a run-time index, so
//! `load_words`, which zeroes only stored words, leaves every word the
//! scalar program reads at a run-time index as the caller (or the loader,
//! for a table) left it. So the composition stands as above, under one more
//! precondition of the wrapped program's run: the data memory holds each
//! table's words at its base, and the run leaves them there.
//!
//! **Narrow arrays at a run-time index (#368).** A run-time load of an
//! array of width `w` below 32 reads its whole data word, so the `lift`
//! and `lift-sim` certificates assume that every word of such an array
//! (not only the touched ones) is below `2^w`: `pre_narrow_<array>`
//! ([`crate::llvm_mem::narrow`]). Nothing in the program makes it true:
//! it is the caller's precondition, as `pre_word_*` is for the touched
//! words, and this certificate states it beside them in its premises and
//! its claim. So the composition stands under it too: the wrapped
//! program's run starts from a data memory whose narrow arrays hold their
//! elements zero-extended.
//!
//! **Run-time stores (#387).** An array that the function stores into at
//! a run-time index ([`crate::llvm_store`]) is written: each of its words
//! is touched and stored, so `load_words` moves all of them out (each
//! data word left 0) and `store_words` moves all the results back. The
//! scalar program does its work on the array's shadow, after the arrays
//! (the layout check here covers each shadow's base and `msize`), with
//! `EXCH`: the `lift` certificate proves, from any data memory whose
//! tables hold their words, that it gives back the memory it found, the
//! shadow too. So the composition stands as above. No narrow premise
//! covers a written array: no run-time load reads its data words.
//!
//! **Poison.** Where an LLVM result word is poison the scalar
//! certificates waive it, so `r_j` is any word: `store_words` may then
//! write a word of `2^w` or more into a narrow element's data word. The
//! claim says only that `r_j` lands there; a poison store refines to any
//! value, so the caller's reading of the element is LLVM's.

use crate::cert::{Certificate, Claim, LiftError, two_checks};
use crate::llvm_ir::Func;
use crate::machine::{self, Mem};
use crate::rmir::{self, Start, Target};
use crate::smtlib::{Script, Sort, and, app, eq, lit, not, zext};
use recant_lift::Lifted;
use recant_mir::ir::Dir;
use recant_syntax::ast::{Name, Procedure, Program, Stmt, StmtKind};
use recant_syntax::check::MAIN;
use recant_syntax::span::Span;

/// The claim's added part for a narrow array read at a run-time index
/// (the module documentation, Run-time loads and tables).
const NARROW_CLAIM: &str = "; from any data memory whose words of a narrow array read at a run-time index are below 2^w (pre_narrow_, the caller's zero-extended elements, beside pre_word_), the precondition the lift and lift-sim certificates assume";

/// The claim, for the query's comment.
const CLAIM: &str = "the load moves move each touched word M[a_k] into its input variable (each stored word's data word left 0, every other variable and data word unchanged), and the store moves, from the end the scalar program's contract gives, move each stored result r_j to its data word (its output variable left 0, every other variable and data word unchanged); neither stops";

/// An array's layout: name, bytes, width, base, a table's words, a
/// written array's shadow (#387).
type Layout<'a> = (&'a str, u32, u32, u32, Option<&'a [u32]>, Option<u32>);

/// The layout and shape rules (the module documentation), returning the
/// inline load-move prefix and store-move suffix of the wrapped `main`.
fn rules(f: &Func, l: &Lifted) -> Result<(Vec<Stmt>, Vec<Stmt>), String> {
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
            )
        })
        .collect();
    let ours: Vec<Layout> = m
        .arrays
        .iter()
        .map(|a| {
            let init = a.init.as_deref();
            (a.name.as_str(), a.bytes, a.width, a.base, init, a.shadow)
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
    if theirs != ours || their_words != our_words || w.msize() != m.msize {
        return Err(format!(
            "the lifter's layout {theirs:?} {their_words:?} (msize {}) is not the checker's {ours:?} {our_words:?} (msize {})",
            w.msize(),
            m.msize
        ));
    }
    let body = |p: &recant_syntax::ast::Program, n: &str| {
        p.procs
            .iter()
            .find(|q| q.name.text == n)
            .map(|q| q.body.clone())
    };
    let core = body(&l.program, MAIN).ok_or("the scalar program has no main")?;
    let main = body(&w.program, MAIN).ok_or("the wrapped program has no main")?;
    let load_len = m.words.len();
    let save_len = m.words.iter().filter(|x| x.stored).count();
    let is_mem = |s: &Stmt| matches!(s.kind, StmtKind::Mem { .. });
    let shaped = main.len() == load_len + core.len() + save_len
        && main[load_len..load_len + core.len()] == core[..]
        && main[..load_len].iter().all(is_mem)
        && main[load_len + core.len()..].iter().all(is_mem)
        && w.program.vars == l.program.vars
        && w.program.procs.len() == 1;
    if !shaped {
        return Err(
            "the wrapped main is not `<load moves>; <the scalar main>; <store moves>`".into(),
        );
    }
    let lowered = |p| recant_mir::lower::lower(p).map_err(|d| format!("{d:?}"));
    if lowered(&w.program)? != w.module || lowered(&l.program)? != l.module {
        return Err("a module is not the lowering of its syntax tree".into());
    }
    Ok((
        main[..load_len].to_vec(),
        main[load_len + core.len()..].to_vec(),
    ))
}

/// Lower a straight-line slice of `main` moves as a standalone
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

/// The `lift-mem` certificate of `l` against the reading `f`.
pub fn wrapper(f: &Func, l: &Lifted, name: &str) -> Result<Certificate, LiftError> {
    let refused = |m: String| LiftError::Refused(format!("{name}: {m}"));
    let (load_stmts, save_stmts) = rules(f, l).map_err(refused)?;
    crate::cert_lift::io_rule(f, &crate::cert_lift::Io::of(l), l.module.vars.len())
        .map_err(refused)?;
    let (Some(m), Some(w)) = (&f.memory, &l.memory) else {
        return Err(refused("no arrays".into()));
    };
    let _checked = recant_mir::wf::check(&w.module).map_err(|e| refused(format!("{e:?}")))?;
    let load_mod = lower_slice(&w.program.vars, load_stmts).map_err(refused)?;
    let store_mod = lower_slice(&w.program.vars, save_stmts).map_err(refused)?;
    let load_checked = recant_mir::wf::check(&load_mod).map_err(|e| refused(format!("{e:?}")))?;
    let store_checked = recant_mir::wf::check(&store_mod).map_err(|e| refused(format!("{e:?}")))?;
    let vars = w.module.vars.len();
    let scalars = f.params.len() - m.words.len();
    let rets = f.rets.len() - m.words.iter().filter(|x| x.stored).count();
    let mut s = Script::new();
    // the narrow premise's sentence only where it is made: the comment is
    // part of the query text, so every other query stays as it was
    let array = "m";
    let narrow = crate::llvm_mem::narrow(f, array);
    let narrow_claim = match narrow.is_empty() {
        true => "",
        false => NARROW_CLAIM,
    };
    s.comment(&format!(
        "recant-smt lift-mem certificate: {name}\nclaim: {CLAIM}{narrow_claim}\nthe first check-sat (the premises) must be sat, the second unsat"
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
    // each touched word named, for the counterexample (an array is not a
    // model value the reader takes)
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
    // load_words: the core's start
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
    // the scalar program's contract, results r_j free
    let r: Vec<String> = (0..f.rets.len())
        .map(|j| s.declare(&format!("result_{j}"), Sort::Bv(32)))
        .collect();
    let mut core_end: Vec<String> = match l.contract {
        recant_lift::Contract::Copy => {
            let mut e = core_start.clone();
            e.truncate(f.params.len());
            e.resize(vars, lit(32, 0));
            e
        }
        recant_lift::Contract::Consume => vec![lit(32, 0); vars],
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
    let put = rmir::encode_machine(&mut s, &store_checked, Target::Main, Dir::Forward, &after)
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
    for (n, t) in &pre {
        s.assert_named(n, t);
    }
    let premises = s.clone();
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
