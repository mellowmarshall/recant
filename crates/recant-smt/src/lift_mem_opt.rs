//! The `lift-mem-opt` certificate (#705, the memory half of #462): a
//! candidate R-MIR module for a lifted function that touches arrays (an
//! optimized `recant_lift::wrap` program) against the LLVM function it came
//! from, on the wrapped program's own layout, in one whole-program query.
//!
//! [`crate::lift_mem::wrapper`] proves the lifter's own wrapped program by
//! its syntax (load moves, scalar body, store moves) and leans on the scalar
//! certificates for the body. An optimized module has no such syntax: the
//! passes rewrite the body's blocks. So this certificate states the whole
//! claim on the candidate's R-MIR encoding with data memory
//! ([`crate::rmir::encode_machine`]) and the checker's scalar reading of the
//! function ([`crate::llvm_walk::encode_poison`]), whose parameters are the
//! integer arguments followed by the touched words, and whose results are
//! the returned words followed by the stored words.
//!
//! **The start.** The integer arguments zero-extended (`pre_slice_*` on a
//! slice length, as the reading states), every other variable 0, and any
//! data memory `M` whose touched word `k` holds the reading's word
//! parameter `k` zero-extended (`pre_word_*`: the layout puts each element
//! zero-extended in its data word), whose tables hold their words
//! (`pre_table_*`) and whose narrow arrays read at a run-time index hold
//! narrow words (`pre_narrow_*`).
//!
//! **The claim.** On every such start that meets the reading's
//! preconditions, the LLVM run stays within every stated unrolling, takes no
//! guarded panic and (with a run-time load) no out-of-bounds or poison
//! index; the candidate run ends without stopping, with
//! - each returned word (unless poison) in its output variable;
//! - each stored word (unless poison) in its data word, and every other
//!   data word as `M` held it;
//! - under the copy contract, each integer argument and each touched word's
//!   input variable as it started, every other variable 0; under the
//!   consuming contract, every variable but the returned words' 0;
//! - every variable ends unparked (`live`).
//!
//! This is the end the lifter's wrapped program states (`crate::lift_mem`,
//! `recant_lift::wrap`), so a candidate it proves can replace it. A function
//! that stores at a run-time index (#387 shadows) is refused: its reading
//! keeps the stored array in the shadows, outside this claim.

use crate::cert::{Certificate, Claim, LiftError, two_checks};
use crate::llvm_bv::LlvmError;
use crate::llvm_ir::Func;
use crate::llvm_mem::DATA;
use crate::machine::{self, Mem};
use crate::rmir::{self, Start, Target};
use crate::smtlib::{Script, Sort, and, app, eq, extract, lit, not, zext};
use recant_lift::{Contract, Lifted};
use recant_mir::ir::Dir;
use recant_mir::wf::Checked;

/// The claim, for the query's comment.
const CLAIM: &str = "on every input meeting the pre_ preconditions (each touched data word the reading's word parameter zero-extended, every table its words), the LLVM run stays within every stated unrolling, takes no guarded panic and no out-of-bounds or poison run-time index, and the candidate wrapped program ends without stopping with each returned word (unless poison) in its output variable, each stored word (unless poison) in its data word, every other data word unchanged, every variable unparked, and every variable as the lifter's contract states";

/// The word `x` of `width` bits as a 32-bit store word.
fn word(width: u32, x: &str) -> String {
    match width > 32 {
        true => extract(31, 0, x),
        false => zext(32 - width, x),
    }
}

/// The `lift-mem-opt` certificate of the candidate wrapped module `c` for
/// `l` (lifted with data memory) against the reading `f` (unrolled as `l`
/// states).
pub fn candidate(f: &Func, l: &Lifted, c: &Checked, name: &str) -> Result<Certificate, LiftError> {
    let refused = |m: String| LiftError::Refused(format!("{name}: {m}"));
    // the layout: the lifter's arrays and touched words are the checker's
    crate::lift_mem_shape::rules(f, l).map_err(refused)?;
    crate::cert_lift::io_rule(f, &crate::cert_lift::Io::of(l), l.module.vars.len())
        .map_err(refused)?;
    crate::llvm_slice::bounds(f).map_err(refused)?;
    let (Some(m), Some(w)) = (&f.memory, &l.memory) else {
        return Err(refused("no arrays".into()));
    };
    if m.written() {
        return Err(refused("a store at a run-time index (#387)".into()));
    }
    if c.module().vars != w.module.vars {
        return Err(refused(
            "the candidate's variables are not the wrapped program's".into(),
        ));
    }
    if m.words.iter().any(|x| x.width > 32) {
        return Err(refused("a touched word wider than 32 bits".into()));
    }
    let vars = w.module.vars.len();
    let scalars = f.params.len() - m.words.len();
    let rets = f.rets.len() - m.words.iter().filter(|x| x.stored).count();
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt lift-mem-opt certificate: {name}\nclaim: {CLAIM}\nthe first check-sat (the premises) must be sat, the second unsat"
    ));
    // the data memory: the reading's own with a run-time load, else fresh
    let tables = crate::llvm_mem::declare(&mut s, f);
    if tables.is_none() {
        s.declare(DATA, Sort::Mem);
    }
    let llvm = crate::llvm_walk::encode_poison(&mut s, f, "p").map_err(|e| match e {
        LlvmError::Loop(m) => LiftError::Loop(m),
        LlvmError::Unreachable(m) | LlvmError::Refused(m) => LiftError::Refused(m),
    })?;
    let at = |x: &crate::llvm_mem::Word| lit(32, u64::from(m.address(x)));
    let sel = |a: &str, x: &crate::llvm_mem::Word| app("select", &[a, &at(x)]);
    let mut pre: Vec<(String, String)> = llvm.pre.clone();
    pre.extend(tables.into_iter().flatten());
    for (k, x) in m.words.iter().enumerate() {
        let p = &llvm.params[scalars + k];
        pre.push((
            format!("pre_word_{k}"),
            eq(&sel(DATA, x), &word(x.width, p)),
        ));
    }
    let mut start: Vec<String> = (0..scalars)
        .map(|i| word(f.params[i].width, &llvm.params[i]))
        .collect();
    start.resize(vars, lit(32, 0));
    let begin = Start {
        words: start.clone(),
        parks: vec![machine::live(); vars],
        mem: Mem {
            array: DATA.to_string(),
            size: lit(32, u64::from(m.msize)),
        },
    };
    let run = rmir::encode_machine(&mut s, c, Target::Main, Dir::Forward, &begin)
        .map_err(|e| refused(e.to_string()))?;
    let run_mem = run.mem.clone().ok_or_else(|| refused("no memory".into()))?;
    for (n, t) in &pre {
        s.assert_named(n, t);
    }
    let premises = s.clone();
    let mut goal = vec![run.ok.clone(), not(&llvm.beyond), not(&llvm.panic)];
    if m.indexed {
        goal.push(not(&llvm.oob));
    }
    // the stored words: each its result unless poison, the rest unchanged
    let mut fin = DATA.to_string();
    for (j, x) in m.words.iter().filter(|x| x.stored).enumerate() {
        let r = rets + j;
        let got = sel(&run_mem, x);
        let put = eq(&got, &zext(32 - f.rets[r], &llvm.rets[r]));
        goal.push(app("=>", &[&not(&llvm.ret_poison[r]), &put]));
        fin = app("store", &[&fin, &at(x), &got]);
    }
    goal.push(eq(&run_mem, &fin));
    // the variables: the returned words, then the contract's end
    let mut end: Vec<Option<String>> = match l.contract {
        Contract::Copy => {
            let mut e: Vec<Option<String>> = start.iter().cloned().map(Some).collect();
            for (k, x) in m.words.iter().enumerate() {
                e[w.inputs[k]] = Some(sel(DATA, x));
            }
            e
        }
        Contract::Consume => vec![Some(lit(32, 0)); vars],
    };
    for j in 0..rets {
        let o = w
            .var(l, l.outputs[j])
            .ok_or_else(|| refused(format!("returned word {j} has no wrapped variable")))?;
        let put = eq(&run.store[o], &zext(32 - f.rets[j], &llvm.rets[j]));
        goal.push(app("=>", &[&not(&llvm.ret_poison[j]), &put]));
        end[o] = None;
    }
    for (got, want) in run.store.iter().zip(&end) {
        if let Some(want) = want {
            goal.push(eq(got, want));
        }
    }
    for park in &run.parks {
        goal.push(eq(park, &machine::live()));
    }
    s.assert_named("lift_mem_opt_differs", &not(&and(&goal)));
    let cert = Certificate {
        lemmas: Vec::new(),
        claim: Claim::LiftMemOpt,
        name: name.to_string(),
        query: two_checks(&premises, &s),
        inputs: llvm.params,
        refine: None,
    };
    // two-word `i64` and four-word `i128` group lemmas
    let cert = crate::lift_two64::attach(f, cert).map_err(refused)?;
    crate::lift_wide128::attach(&f.wide, cert).map_err(refused)
}
