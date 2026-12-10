//! The lift certificate (whole-program form): a lifted `main` against the
//! LLVM function it came from, under the program's contract
//! (`recant_lift::consume`, #263), on every input that meets the LLVM
//! preconditions ([`crate::llvm_bv`]). For a function whose loops the
//! lifter unrolled, `f` is the checker's unrolling of it by the lifter's
//! statement ([`crate::llvm_unroll::by`]), and the claim adds that no run
//! goes past it.
//!
//! - **Copy**: run forward from the start store (the inputs
//!   zero-extended, every other variable 0), the program ends with its
//!   inputs unchanged, every ancilla 0 and, unless the LLVM result word j
//!   is poison, that word in output variable `outputs[j]`.
//! - **Consume**: run forward from the same start, the program ends with
//!   result word j (unless poison) in `outputs[j]` and every other
//!   variable 0; and run backward (R-MIR `uncall`) from that end, it ends
//!   with the start again: the program maps the inputs to the results
//!   and the results back to the inputs.
//!
//! **The data memory (#361).** When the function reads at a run-time
//! index ([`crate::llvm_mem`], `Kind::Load`), both runs read one data
//! memory, the array [`crate::llvm_mem::DATA`]: any memory whose tables
//! hold their words (`pre_table_*`), the R-MIR run on R-MIR's encoding
//! with the data memory ([`rmir::encode_machine`], `msize` the checker's).
//! The claim adds that the run ends with the memory as it found it, and
//! that no run reaches a load whose index is poison or not below its
//! array's length (`oob`): the bound of every run-time index, proven
//! here on the checker's reading, never assumed.
//!
//! **One check per goal with a run-time store (#423), and stepped store
//! lemmas (#482).** The claim is a conjunction of goals (the run ends, the
//! memory, each result word, each other variable); with a run-time store
//! each goal is checked alone (`cert::each_check`), which proves the same
//! conjunction. On loop-free narrow multi-store kernels without history
//! words (`arrays::huffman::count_lengths`), [`crate::lift_store_steps`]
//! proves the shadow invariant `< 2^w` and uncompute memory restoration
//! one store at a time (`fill`, `store k`, `unstore k`, cold max rlimit
//! 6,145,504) with `Refine::Steps` whole-run fallback for counterexamples.
//!
//! **The backward part is a stated redundancy.** R-MIR's inverse law
//! (core's inverse theorem; the `invert` certificate proves it for every
//! lifted program, `proofs::invert_certificates_on_the_real_programs`)
//! says that a backward run from the end of any forward run that ends
//! gives that run's start. So the backward claim follows from the forward
//! run ending, which the claim already holds, and no program can refute it
//! alone: dropping it weakens nothing this certificate decides. It is kept
//! so that the query states the consuming contract whole (`x → f(x)` and
//! back), not only its forward half.

use crate::cert::{Certificate, Claim, LiftError, each_check, two_checks};
use crate::llvm_bv::LlvmError;
use crate::llvm_ir::Func;
use crate::llvm_walk;
use crate::machine::Mem;
use crate::rmir::{EncodeError, Run, Start, Target};
use crate::smtlib::{Script, and, app, eq, lit, not, zext};
use recant_lift::{Contract, Lifted};
use recant_mir::ir::Dir;
use recant_mir::wf::Checked;

/// What a lifted program's store holds, and its contract.
#[derive(Clone, Copy, Debug)]
pub struct Io<'a> {
    /// The width of each input, the first store variables in order.
    pub inputs: &'a [u32],
    /// The store variable of each result word.
    pub outputs: &'a [usize],
    /// The claim the program makes.
    pub contract: Contract,
    /// The stated read-only slice capacities.
    pub slices: &'a [recant_lift::Slice],
    /// The lift, whose division chains run as their effect
    /// ([`crate::rmir_div`]); none: every chain runs as its code.
    pub lifted: Option<&'a Lifted>,
}

impl<'a> Io<'a> {
    /// The store and contract the lifter states for `l`.
    pub fn of(l: &'a Lifted) -> Self {
        Io {
            inputs: &l.inputs,
            outputs: &l.outputs,
            contract: l.contract,
            slices: &l.slices,
            lifted: Some(l),
        }
    }
}

/// The claim's statement, for the query's comment.
fn claim(contract: Contract) -> &'static str {
    match contract {
        Contract::Copy => {
            "on every input meeting the pre_ preconditions, the LLVM run stays within every loop unrolling the lifter states and takes no guarded panic, and the lifted program ends with the inputs unchanged, every ancilla 0 and, unless an LLVM result word is poison, that word in its output variable"
        }
        Contract::Consume => {
            "on every input meeting the pre_ preconditions, the LLVM run stays within every loop unrolling the lifter states and takes no guarded panic, the lifted program ends with each LLVM result word (unless poison) in its output variable and every other variable 0, and the backward run from that end ends with the start"
        }
    }
}

/// The claim's added part for a function with a run-time load (the
/// module documentation, The data memory).
const MEMORY_CLAIM: &str = "; both runs read one data memory, any memory whose constant tables hold their words (the pre_table_ premises), the R-MIR run ends with that memory unchanged (and so does the backward run), and no run reaches a run-time load whose index is poison or not below its array's length (not oob)";

/// The rule of the store and output map, for both lift certificates
/// (this one and `lift-sim`, [`crate::sim_lift`]): the inputs have the
/// LLVM parameters' widths; there is one output variable per LLVM result
/// word, no two the same, each among the `vars` store variables, and,
/// under the copy contract, after the inputs (an output is never an
/// input). A claim over a map that breaks it could drop a result word or
/// leave a variable out of the "every other variable" claim.
pub(crate) fn io_rule(f: &Func, io: &Io, vars: usize) -> Result<(), String> {
    crate::llvm_slice::all_stated(f, io.slices)?;
    let widths: Vec<u32> = f.params.iter().map(|p| p.width.min(32)).collect();
    if widths != io.inputs || f.rets.len() != io.outputs.len() {
        return Err(format!(
            "the LLVM signature has widths {widths:?} -> {:?}, the lifted program {:?} -> {} words",
            f.rets,
            io.inputs,
            io.outputs.len()
        ));
    }
    let mut seen = io.outputs.to_vec();
    seen.sort_unstable();
    seen.dedup();
    let first = match io.contract {
        Contract::Copy => io.inputs.len(),
        Contract::Consume => 0,
    };
    if seen.len() != io.outputs.len() || io.outputs.iter().any(|o| *o < first || *o >= vars) {
        return Err(format!(
            "output variables {:?} are not distinct among variables {first}..{vars}",
            io.outputs
        ));
    }
    Ok(())
}

/// The lift certificate of lifted `main` of `c` with the store and
/// contract `io` against the LLVM function `f`.
pub fn lift(f: &Func, c: &Checked, io: &Io, name: &str) -> Result<Certificate, LiftError> {
    let div = io.lifted.and_then(|l| crate::rmir_div::Chains::of(f, l));
    lift_with(f, c, io, name, div.as_ref())
}

/// [`lift`], the chains of `div` run as their effect (none: every chain
/// runs as its code).
pub fn lift_with(
    f: &Func,
    c: &Checked,
    io: &Io,
    name: &str,
    div: Option<&crate::rmir_div::Chains>,
) -> Result<Certificate, LiftError> {
    let cert = lift_words(f, c, io, name, div)?;
    let refused = |m: String| LiftError::Refused(format!("{name}: {m}"));
    // two-word `i64` and four-word `i128` group lemmas
    let cert = crate::lift_two64::attach(f, cert).map_err(refused)?;
    let mut cert = crate::lift_wide128::attach(&f.wide, cert).map_err(refused)?;
    // a group run as its effect carries the check's lemmas, these among them
    if div.is_some_and(|d| d.wide_used()) {
        let mut seen = std::collections::HashSet::new();
        cert.lemmas.retain(|c| seen.insert(c.query.clone()));
    }
    Ok(cert)
}

fn lift_words(
    f: &Func,
    c: &Checked,
    io: &Io,
    name: &str,
    div: Option<&crate::rmir_div::Chains>,
) -> Result<Certificate, LiftError> {
    let refused = |m: String| LiftError::Refused(format!("{name}: {m}"));
    let vars = c.module().vars.len();
    io_rule(f, io, vars).map_err(refused)?;
    crate::llvm_slice::bounds(f).map_err(refused)?;
    let mut s = Script::new();
    // the memory's part of the claim only where it is made: the comment is
    // part of the query text, so every other query stays as it was
    let memory = match f.memory.as_ref().is_some_and(|m| m.indexed) {
        true => MEMORY_CLAIM,
        false => "",
    };
    s.comment(&format!(
        "recant-smt lift certificate: {name}\nclaim: {}{memory}\nthe first check-sat (the premises) must be sat, the second unsat",
        claim(io.contract)
    ));
    let tables = crate::llvm_mem::declare(&mut s, f);
    // each pure scalar call: its callee's function uninterpreted on both
    // sides, each checked site run as its effect (`crate::rmir_scall`)
    // (on the module encoded: the lift's own)
    let calls = (io.lifted)
        .filter(|l| c.module() == &l.module)
        .and_then(|l| crate::rmir_scall::Sites::of(f, l));
    if !f.callees.is_empty() && calls.is_none() {
        return Err(refused("a call with no structurally checked site".into()));
    }
    // with a word group run as its effect, the reading defines its
    // outputs as their functions (`crate::rmir_wide`)
    let summed = div.and_then(|d| d.wide()).map(|w| w.reading(f));
    let reading = summed.as_ref().unwrap_or(f);
    let llvm = llvm_walk::encode_poison(&mut s, reading, "p").map_err(|e| match e {
        LlvmError::Loop(m) => LiftError::Loop(m),
        LlvmError::Unreachable(m) | LlvmError::Refused(m) => LiftError::Refused(m),
    })?;
    let mut start: Vec<String> = llvm
        .params
        .iter()
        .zip(&f.params)
        .map(|(p, param)| {
            if param.width > 32 {
                crate::smtlib::extract(31, 0, p)
            } else {
                zext(32 - param.width, p)
            }
        })
        .collect();
    start.resize(vars, lit(32, 0));
    let encoded = |e: EncodeError| match e {
        EncodeError::Loop { .. } => LiftError::Loop(e.to_string()),
        _ => LiftError::Refused(e.to_string()),
    };
    // with a run-time load, both runs read the data memory `DATA`
    let msize = f.memory.as_ref().map_or(0, |m| m.msize);
    let encode = |s: &mut Script, dir: Dir, words: &[String], mem: Option<&String>| {
        match (&tables, mem) {
            (Some(_), Some(m)) => {
                let start = Start {
                    words: words.to_vec(),
                    parks: vec![crate::machine::live(); words.len()],
                    mem: Mem {
                        array: m.clone(),
                        size: lit(32, u64::from(msize)),
                    },
                };
                crate::rmir_div::encode_machine(
                    s,
                    c,
                    (Target::Main, dir),
                    &start,
                    (div, calls.as_ref()),
                )
            }
            _ => crate::rmir_div::encode(s, c, (Target::Main, dir), words, (div, calls.as_ref())),
        }
        .map_err(encoded)
    };
    let data = crate::llvm_mem::DATA.to_string();
    let run: Run = encode(&mut s, Dir::Forward, &start, Some(&data))?;
    let back = match io.contract {
        Contract::Consume => Some(encode(&mut s, Dir::Backward, &run.store, run.mem.as_ref())?),
        Contract::Copy => None,
    };
    for (n, t) in llvm.pre.iter().chain(tables.iter().flatten()) {
        s.assert_named(n, t);
    }
    let mut lemmas = crate::rmir_div::used(&mut s, div);
    lemmas.extend(calls.iter().flat_map(|c| c.lemmas.iter().cloned()));
    let premises = s.clone();
    // a run past a stated unrolling has no LLVM result here: it fails
    let mut goal = vec![run.ok.clone(), not(&llvm.beyond), not(&llvm.panic)];
    if tables.is_some() {
        goal.push(not(&llvm.oob));
    }
    if let Some(m) = &run.mem {
        goal.push(eq(m, &data));
    }
    for (j, o) in io.outputs.iter().enumerate() {
        let w = f.rets[j];
        let word = eq(&run.store[*o], &zext(32 - w, &llvm.rets[j]));
        goal.push(app("=>", &[&not(&llvm.ret_poison[j]), &word]));
    }
    for (i, w) in run.store.iter().enumerate() {
        if io.outputs.contains(&i) {
            continue;
        }
        goal.push(match io.contract {
            Contract::Copy => eq(w, &start[i]),
            Contract::Consume => eq(w, &lit(32, 0)),
        });
    }
    if let Some(b) = back {
        if let Some(m) = &b.mem {
            goal.push(eq(m, &data));
        }
        goal.push(b.ok);
        goal.extend(b.store.iter().zip(&start).map(|(a, x)| eq(a, x)));
    }
    if let Some(mut stepped) =
        crate::lift_store_steps::cert(f, c, io, name, (&premises, &s, &goal, &llvm.params))
    {
        stepped.lemmas.extend(lemmas);
        return Ok(stepped);
    }
    // with a run-time store, each goal is checked alone (#423): the
    // solver then meets one result word, or the memory, at a time; every
    // other query keeps its one check
    if div.is_some_and(|d| d.wide_used()) {
        let mut seen_goal = std::collections::HashSet::new();
        goal.retain(|g| seen_goal.insert(g.clone()));
    }
    let query = match f.memory.as_ref().is_some_and(|m| m.written()) {
        true => each_check(&premises, &s, &goal),
        false => {
            s.assert_named("lift_differs", &not(&and(&goal)));
            two_checks(&premises, &s)
        }
    };
    Ok(Certificate {
        lemmas,
        claim: Claim::Lift,
        name: name.to_string(),
        query,
        inputs: llvm.params,
        refine: None,
    })
}
