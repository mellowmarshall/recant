//! Shared test-free certificate proof helpers across `recant-smt` integration test targets.

use crate::support::opt_programs::Real;
use crate::support::{demangled, examples, ir, memory_examples, prove, words, z3};
use recant_backend::{Compiled, compile, compile_mem};
use recant_lift::Lifted;
use recant_mir::ir::Module;
use recant_mir::wf;
use recant_smt::cert::{Certificate, Outcome};
use recant_smt::llvm_ir::{self, Func};
use recant_smt::model::Val;
use recant_smt::rewrite_cert::rewrite;
use recant_smt::sim_backend::backend_backward;

/// What the real programs do on a counterexample, for the failure message.
pub type Confirm<'a> = &'a dyn Fn(&Certificate, &[(String, Val)]) -> String;

/// Prove every certificate; print a line per certificate and a summary; gives how many were proved. A
/// refuted one fails with its counterexample and what `confirm` says the
/// real programs do on it.
pub fn prove_all(test: &str, certs: &[Certificate], confirm: Confirm) -> usize {
    let z3 = z3();
    let (mut total, mut largest) = (0.0, (0, String::new()));
    // decided at once (#194), read in order
    let verdicts = recant_smt::cert_par::each(certs, |c| prove(&z3, c));
    for (c, v) in certs.iter().zip(verdicts) {
        let v = v.unwrap_or_else(|e| panic!("{}: {e}", c.name));
        match &v.outcome {
            Outcome::Proved => {}
            Outcome::Refuted(cex) => panic!(
                "{}: refuted; counterexample {cex:x?}\n{}",
                c.name,
                confirm(c, cex)
            ),
            Outcome::Vacuous => panic!("{}: the premises contradict each other", c.name),
            Outcome::Unknown(why) => panic!("{}: undecided ({why})", c.name),
        }
        let form = if v.abstracted { "abstract" } else { "exact" };
        println!(
            "{test}: {:<44} proved ({form:<8}) in {:>6.3} s, rlimit {:>11}, {:>7} bytes",
            c.name,
            v.secs,
            v.rlimit,
            v.query.len()
        );
        total += v.secs;
        if v.query.len() > largest.0 {
            largest = (v.query.len(), c.name.clone());
        }
    }
    println!(
        "{test}: {} certificates proved, {total:.3} s in all; largest query {} ({} bytes)",
        certs.len(),
        largest.1,
        largest.0,
    );
    certs.len()
}

/// The word of a counterexample value.
pub fn word(cex: &[(String, Val)], i: usize) -> u32 {
    match cex[i].1 {
        Val::Bv(b) => b as u32,
        Val::Bool(_) => panic!("a word"),
    }
}

/// The blocks of `after` that differ from those of `before`, counted
/// here (not by the certificate).
fn differing(before: &Module, after: &Module) -> usize {
    let procs = |m: &Module| m.procs.iter().chain([&m.main]).cloned().collect::<Vec<_>>();
    procs(before)
        .iter()
        .zip(procs(after))
        .map(|(p, q)| {
            p.blocks
                .iter()
                .zip(&q.blocks)
                .filter(|(x, y)| x != y)
                .count()
        })
        .sum()
}

/// The rewrite certificates of `after` against `before`: one per block
/// that differs.
pub fn rewrite_certs(before: &Module, after: &Module, name: &str) -> Vec<Certificate> {
    let (a, b) = (
        wf::check(before).expect("checked"),
        wf::check(after).expect("checked"),
    );
    let out = rewrite(&a, &b, name).unwrap_or_else(|e| panic!("{name}: {e}"));
    assert_eq!(
        out.len(),
        differing(before, after),
        "{name}: one certificate per changed block"
    );
    out
}

/// Lift a single function by demangled name from `ir_text`.
pub fn lift_sym(ir_text: &str, name: &str) -> (String, Func, Lifted) {
    let sym = llvm_ir::defines(ir_text)
        .into_iter()
        .find(|s| demangled(s) == name)
        .unwrap_or_else(|| panic!("no symbol {name}"));
    let f = llvm_ir::read(ir_text, &sym).unwrap_or_else(|e| panic!("{name}: {e}"));
    let l = recant_lift::lift(ir_text, &sym).unwrap_or_else(|e| panic!("{name}: {e}"));
    (format!("lifted {name}"), f, l)
}

/// Fast representative set of `Real` programs: every example plus 2 lifted kernels.
pub fn sample_real_programs() -> Vec<Real> {
    let mut out = Vec::new();
    for ex in examples() {
        let n = ex.module.vars.len();
        let mut starts: Vec<Vec<u32>> = ex.runs.iter().map(|r| r.start.clone()).collect();
        starts.extend(
            words(8 * n + 1, 31)
                .chunks_exact(n)
                .take(4)
                .map(<[u32]>::to_vec),
        );
        out.push(Real {
            name: ex.file,
            module: ex.module,
            starts,
        });
    }
    for name in ["kernels::qr", "kernels::ops_inplace"] {
        let (label, _, l) = lift_sym(ir::ir_host(), name);
        let n = l.inputs.len() as u32;
        out.push(Real {
            name: label,
            module: l.module.clone(),
            starts: vec![
                l.store(&vec![1; n as usize]),
                l.store(&(2..n + 2).collect::<Vec<u32>>()),
            ],
        });
    }
    out
}

/// `p` with its assembly text changed by `edit` and assembled again.
pub fn changed(p: &Compiled, edit: &dyn Fn(&str) -> String) -> Compiled {
    let asm = edit(&p.asm);
    assert_ne!(asm, p.asm, "the edit changes the code");
    let program = recant_emu::asm::assemble(&asm).expect("assembles");
    Compiled {
        asm,
        program,
        ..p.clone()
    }
}

/// The memory example `file`'s module.
pub fn memory_module(file: &str) -> Module {
    memory_examples()
        .into_iter()
        .find(|e| e.file == file)
        .unwrap_or_else(|| panic!("{file}"))
        .module
}

/// The solver outcome of `c`.
pub fn outcome(c: &Certificate) -> Outcome {
    prove(&z3(), c)
        .unwrap_or_else(|e| panic!("{}: {e}", c.name))
        .outcome
}

/// Assert that `c` is refuted by the solver.
pub fn refuted(c: &Certificate) {
    let o = outcome(c);
    assert!(matches!(o, Outcome::Refuted(_)), "{}: {o:?}", c.name);
}

/// The module of the program text `src`.
pub fn parsed(src: &str) -> Module {
    let prog = recant_syntax::parse(src).expect("parses");
    recant_mir::lower::lower(&prog).expect("lowers")
}

/// Every memory example compiled at its memory size and with none, when
/// that program uses the memory or park flags: its name, module and code.
pub fn memory_programs() -> Vec<(String, Module, Compiled)> {
    let mut out = Vec::new();
    for ex in memory_examples() {
        let c = wf::check(&ex.module).expect("checked");
        let msize = (ex.runs[0].start.len() - ex.module.vars.len()) as u32;
        let both = [(msize, compile_mem(&c, msize)), (0, compile(&c))];
        for (n, (k, p)) in both.into_iter().enumerate() {
            let p = p.unwrap_or_else(|e| panic!("{}: {e}", ex.file));
            if p.uses_memory() && (n == 0 || msize != 0) {
                out.push((format!("{} msize {k}", ex.file), ex.module.clone(), p));
            }
        }
    }
    out
}

/// `backend-sim backward` of every memory program.
pub fn backward_certificates() -> Vec<Certificate> {
    let mut out = Vec::new();
    for (name, m, p) in memory_programs() {
        let c = wf::check(&m).expect("checked");
        out.push(backend_backward(&c, &p, &name).unwrap_or_else(|e| panic!("{name}: {e}")));
    }
    out
}
