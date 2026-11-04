//! The `rewrite` certificates (crate README, The rewrite certificate) of
//! the linear-region pass (`recant-opt`, issue #150) on the real
//! programs: every candidate the pass makes, kept or not, is proved
//! against the module it rewrites; every optimized program is proved
//! against its original, and its backend and inverter certificates still
//! prove. Near misses: a rewrite with one shift amount off by one is
//! refuted (and the interpreter confirms it), and a rewrite that changes
//! a block's head is refused. Needs Z3 (scripts/smt/setup.sh).

use crate::proofs::prove_all;
use crate::support::{CANDIDATES, CHANGED_PROGRAMS, Real, real_programs, z3};
use recant_mir::interp::run;
use recant_mir::ir::{Dir, Expr, Instr, Module, ShiftOp};
use recant_mir::wf;
use recant_opt::pass::{optimize, optimize_with};
use recant_smt::cert::{self, Certificate, Outcome};
use recant_smt::rewrite_cert::rewrite;
use recant_smt::rmir::Target;
use recant_smt::{sim_backend, sim_invert};

/// The rewrite certificates of `after` against `before`.
fn certs(before: &Module, after: &Module, name: &str) -> Vec<Certificate> {
    let (a, b) = (
        wf::check(before).expect("checked"),
        wf::check(after).expect("checked"),
    );
    rewrite(&a, &b, name).unwrap_or_else(|e| panic!("{name}: {e}"))
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn every_candidate_rewrite_is_proved() {
    let mut all = Vec::new();
    let mut candidates = 0;
    for p in real_programs() {
        let mut k = 0;
        optimize_with(&p.module, &mut |before, c| {
            candidates += 1;
            k += 1;
            all.extend(certs(
                before,
                &c.module,
                &format!("{} c{k} {:?}", p.name, c.method),
            ));
        });
    }
    prove_all("rewrite", &all, &|_, _| String::new());
    assert_eq!(candidates, CANDIDATES);
}

/// The optimized programs that differ from their originals.
fn changed() -> Vec<(Real, Module)> {
    real_programs()
        .into_iter()
        .filter_map(|p| {
            let (o, _) = optimize(&p.module);
            (o != p.module).then_some((p, o))
        })
        .collect()
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn every_optimized_program_is_proved_against_its_original() {
    let ch = changed();
    assert_eq!(ch.len(), CHANGED_PROGRAMS);
    let all: Vec<Certificate> = ch
        .iter()
        .flat_map(|(p, o)| certs(&p.module, o, &format!("{} optimized", p.name)))
        .collect();
    prove_all("rewrite-whole", &all, &|_, _| String::new());
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn optimized_programs_keep_their_backend_and_inverter_certificates() {
    let ch = changed();
    let (mut fwd, mut back, mut inv) = (Vec::new(), Vec::new(), Vec::new());
    for (p, o) in &ch {
        let c = wf::check(o).expect("checked");
        let compiled = recant_backend::compile(&c).unwrap_or_else(|e| panic!("{}: {e}", p.name));
        let name = format!("{} optimized", p.name);
        fwd.push(
            sim_backend::backend(&c, &compiled, &name).unwrap_or_else(|e| panic!("{name}: {e}")),
        );
        back.push(
            sim_backend::backend_back(&c, &compiled, &name)
                .unwrap_or_else(|e| panic!("{name}: {e}")),
        );
        let targets = (0..o.procs.len()).map(Target::Proc).chain([Target::Main]);
        for t in targets {
            let what = format!("{name} {t:?}");
            inv.push(sim_invert::invert(&c, t, &what).unwrap_or_else(|e| panic!("{what}: {e}")));
        }
    }
    assert_eq!(
        prove_all("backend-sim-optimized", &fwd, &|_, _| String::new()),
        CHANGED_PROGRAMS
    );
    assert_eq!(
        prove_all("backend-back-sim-optimized", &back, &|_, _| String::new()),
        CHANGED_PROGRAMS
    );
    prove_all("invert-sim-optimized", &inv, &|_, _| String::new());
}

/// `m` with the first left shift in a `^=` of `main`, at an instruction
/// the pass wrote, one place further.
fn shift_off_by_one(original: &Module, m: &Module) -> Module {
    fn bump(e: &mut Expr) -> bool {
        match e {
            Expr::Shift(ShiftOp::Left, _, k) if *k < 31 => {
                *k += 1;
                true
            }
            Expr::Bin(_, a, b) => bump(a) || bump(b),
            Expr::Not(a) | Expr::Shift(_, a, _) => bump(a),
            _ => false,
        }
    }
    let mut out = m.clone();
    for (b, ob) in out.main.blocks.iter_mut().zip(&original.main.blocks) {
        for i in b.body.iter_mut().filter(|i| !ob.body.contains(i)) {
            if let Instr::Update { e, .. } = i
                && bump(e)
            {
                return out;
            }
        }
    }
    panic!("no rewritten shift to change");
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_rewrite_with_a_wrong_shift_is_refuted() {
    let z3 = z3();
    let p = real_programs()
        .into_iter()
        .find(|p| p.name == "lifted kernels::qr_a")
        .expect("qr_a lifts");
    let (o, _) = optimize(&p.module);
    let wrong = shift_off_by_one(&p.module, &o);
    let refuted = certs(&p.module, &wrong, "qr_a, one shift off by one")
        .iter()
        .map(|c| cert::prove(&z3, c).expect("decided").outcome)
        .filter(|v| matches!(v, Outcome::Refuted(_)))
        .count();
    assert_eq!(refuted, 1, "the changed block is refuted");
    // the interpreter sees it too, on the program's own starts
    let (a, b) = (
        wf::check(&p.module).expect("checked"),
        wf::check(&wrong).expect("checked"),
    );
    let differs = p.starts.iter().any(|st| {
        let fuel = recant_lift::FUEL;
        run(&a, Dir::Forward, fuel, 0, st) != run(&b, Dir::Forward, fuel, 0, st)
    });
    assert!(differs, "the interpreter shows the wrong shift");
}

/// A rewrite that changes a block's head (here: the order of `begin`'s
/// values, which R-MIR's check allows) is refused: the certificate
/// compares bodies under one head only.
#[test]
fn a_rewrite_that_changes_a_head_is_refused() {
    let p = real_programs()
        .into_iter()
        .find(|p| p.name == "shift_rotate.rc")
        .expect("the example");
    let (o, _) = optimize(&p.module);
    let mut wrong = o.clone();
    let b = &mut wrong.main.blocks[0];
    if let recant_mir::ir::Link::Ends(vs) = &mut b.head {
        vs.swap(0, 1);
    }
    let (a, c) = (
        wf::check(&p.module).expect("checked"),
        wf::check(&wrong).expect("still well formed"),
    );
    let e = rewrite(&a, &c, "head changed").expect_err("refused");
    assert!(e.to_string().contains("head"), "{e}");
}
