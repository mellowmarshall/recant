//! The backend certificates on the real programs: every procedure of the
//! examples and every lifted function that slice 1's encoder takes,
//! compiled by `recant-backend`; `backend` and `backend-back` for each,
//! proved by Z3 (the audit run checks the kept answers again). A refuted one fails
//! with what the emulator and the interpreter do on the counterexample. A
//! negative control on the same real code: a program against the R-MIR of
//! its inverse is refuted, and the emulator and the interpreter confirm
//! the counterexample. Needs Z3 for the proofs (scripts/smt/setup.sh).

use crate::proofs::{prove_all, word};
use crate::support::{Built, LIMIT, SPILLED_LIFTED, built, compiled_lifted, examples, z3};
use recant_backend::exec::Outcome as Emu;
use recant_backend::regs::Home;
use recant_emu::isa::Reg;
use recant_emu::machine::Dir as EmuDir;
use recant_mir::interp::run;
use recant_mir::invert;
use recant_mir::ir::Dir;
use recant_mir::wf;
use recant_smt::backend_cert::{backend, backend_back};
use recant_smt::cert::{self, Certificate, Claim, Outcome};
use recant_smt::model::Val;

/// Fuel for the interpreter (loop-free: one unit per call level).
const FUEL: u32 = 64;

/// The certificates of every program slice 1 accepts.
fn certificates(all: &[Built]) -> Vec<Certificate> {
    let mut certs = Vec::new();
    for b in all {
        let c = wf::check(&b.module).expect("checked");
        let one = backend(&c, &b.compiled, &b.name).unwrap_or_else(|e| panic!("{}: {e}", b.name));
        let two = backend_back(&b.compiled, &b.name).unwrap_or_else(|e| panic!("{}: {e}", b.name));
        certs.push(one);
        certs.push(two);
    }
    certs
}

/// What the emulator and the interpreter do on a counterexample.
fn confirm(all: &[Built], c: &Certificate, cex: &[(String, Val)]) -> String {
    let Some(b) = all.iter().find(|b| b.name == c.name) else {
        return format!("no program {}", c.name);
    };
    let start: Vec<u32> = (0..cex.len()).map(|i| word(cex, i)).collect();
    let p = &b.compiled;
    let ci = wf::check(&b.module).expect("checked");
    let mir = run(&ci, Dir::Forward, FUEL, 0, &start);
    let fwd = p.run(p.load(&start, EmuDir::Forward), LIMIT);
    let back = match &fwd {
        Emu::Done(end) => shown(p, &p.run(p.load(end, EmuDir::Backward), LIMIT)),
        other => format!("(no clean end to run back from: {})", shown(p, other)),
    };
    format!(
        "from {start:x?}: R-MIR forward {mir:x?}; recant-emu forward {}; recant-emu back {back}",
        shown(p, &fwd)
    )
}

/// An emulator outcome, short: the store, and every other register and
/// data word that is not 0 (the frame's variable words included).
fn shown(p: &recant_backend::Compiled, o: &Emu) -> String {
    let m = match o {
        Emu::Done(store) => return format!("Done({store:x?})"),
        Emu::Limit => return "Limit".to_string(),
        Emu::Unclean(m) | Emu::Assert(m) | Emu::Trap(_, m) => m,
    };
    let nonzero = |ws: &[u32]| -> Vec<(usize, u32)> {
        ws.iter()
            .copied()
            .enumerate()
            .filter(|(_, w)| *w != 0)
            .collect()
    };
    let kind = match o {
        Emu::Unclean(_) => "Unclean".to_string(),
        Emu::Assert(_) => "Assert".to_string(),
        Emu::Trap(t, _) => format!("Trap {t}"),
        _ => String::new(),
    };
    format!(
        "{kind} at pc {}, br {:x}: store {:x?}, registers [{}], data [{}]",
        m.pc,
        m.br,
        p.store(m),
        nonzero(&m.regs)
            .iter()
            .filter(|(r, _)| {
                (0..p.layout.vars())
                    .all(|i| p.layout.home(i) != Home::Reg(Reg::from_bits(*r as u32)))
            })
            .map(|(r, w)| format!("r{r} = {w:#x}"))
            .collect::<Vec<_>>()
            .join(", "),
        nonzero(&m.mem)
            .iter()
            .map(|(a, w)| format!("[{a}] = {w:#x}"))
            .collect::<Vec<_>>()
            .join(", ")
    )
}

/// Every program slice 1 accepts compiles and encodes on both sides,
/// without the solver; each query has the same text when built twice.
#[test]
fn every_program_slice_1_accepts_is_compiled_and_encoded() {
    let (all, refused) = built();
    for (name, e) in &refused {
        println!("backend: not compiled: {name}: {e}");
    }
    assert!(refused.is_empty(), "the backend spills: nothing is refused");
    let (a, b) = (certificates(&all), certificates(&all));
    for (x, y) in a.iter().zip(&b) {
        assert_eq!(x.query, y.query, "{} {:?}", x.name, x.claim);
    }
    println!(
        "backend: {} programs compiled and encoded, {} refused by the backend",
        all.len(),
        refused.len()
    );
    assert!(all.len() >= 20, "{} programs", all.len());
}

/// Every lifted function, loops included, on recant-emu against the
/// interpreter: each start whose R-MIR run finishes at fuel and budget
/// [`FUEL`] ends on the emulator with the same store and every other
/// register and data word 0, and the emulator's backward run from that end
/// gives the start back, as R-MIR's does; at least two starts of each
/// finish. [`SPILLED_LIFTED`] of them need the spilled layout.
#[test]
fn every_lifted_function_runs_on_the_emulator_as_on_the_interpreter() {
    let all = compiled_lifted();
    let (mut spilled, mut finished, mut stopped) = (0, 0, 0);
    for b in &all {
        let c = wf::check(&b.module).expect("checked");
        let p = &b.compiled;
        spilled += usize::from(p.layout.is_spilled());
        let mut both_ways = 0;
        for st in &b.starts {
            let Ok(end) = run(&c, Dir::Forward, FUEL, FUEL, st) else {
                stopped += 1;
                continue;
            };
            assert_eq!(run(&c, Dir::Backward, FUEL, FUEL, &end).as_ref(), Ok(st));
            let fwd = p.run(p.load(st, EmuDir::Forward), LIMIT);
            assert_eq!(fwd, Emu::Done(end.clone()), "{} from {st:x?}", b.name);
            let back = p.run(p.load(&end, EmuDir::Backward), LIMIT);
            assert_eq!(back, Emu::Done(st.clone()), "{} back from {end:x?}", b.name);
            both_ways += 1;
        }
        assert!(both_ways >= 2, "{}: {both_ways} starts finish", b.name);
        finished += both_ways;
    }
    println!(
        "emulator: {} lifted functions ({spilled} spilled), {finished} starts finish both ways, {stopped} stop in R-MIR at fuel {FUEL}",
        all.len()
    );
    assert_eq!(spilled, SPILLED_LIFTED, "spilled lifted functions");
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn backend_certificates_on_every_program_slice_1_accepts() {
    let (all, _) = built();
    let certs = certificates(&all);
    let (fwd, back): (Vec<Certificate>, Vec<Certificate>) =
        certs.into_iter().partition(|c| c.claim == Claim::Backend);
    let check = |c: &Certificate, cex: &[(String, Val)]| confirm(&all, c, cex);
    let n = prove_all("backend", &fwd, &check) + prove_all("backend-back", &back, &check);
    assert_eq!(n, 2 * all.len(), "backend and backend-back certificates");
}

/// A wrong backend claim on real code: the compiled ChaCha quarter round
/// against the R-MIR of its inverse. It is refuted, and on the
/// counterexample the emulator's forward run gives the R-MIR forward run's
/// store, not the inverse's.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_wrong_backend_claim_is_refuted_with_a_real_counterexample() {
    let ex = examples()
        .into_iter()
        .find(|e| e.file == "chacha_quarter_round.rc")
        .expect("the example");
    let c = wf::check(&ex.module).expect("checked");
    let p = recant_backend::compile(&c).expect("compiles");
    let mut inv = ex.module.clone();
    inv.main = invert::proc(&ex.module.main);
    let ci = wf::check(&inv).expect("checked");
    let wrong = backend(&ci, &p, "the quarter round against its inverse").expect("built");
    let Outcome::Refuted(cex) = cert::prove(&z3(), &wrong).expect("decided").outcome else {
        panic!("the wrong claim is not refuted");
    };
    let start: Vec<u32> = (0..cex.len()).map(|i| word(&cex, i)).collect();
    let forward = run(&c, Dir::Forward, FUEL, 0, &start).expect("runs");
    let inverse = run(&ci, Dir::Forward, FUEL, 0, &start).expect("runs");
    let emu = p.run(p.load(&start, EmuDir::Forward), LIMIT);
    println!("refuted: from {start:x?} recant-emu gives {emu:x?}, the inverse R-MIR {inverse:x?}");
    assert_eq!(emu, Emu::Done(forward));
    assert_ne!(emu, Emu::Done(inverse));
}
