//! A run-time index that is a `phi` of constants on RV32IM (#539), on the
//! trusted side: the workloads' `deflate::length_index`, whose index is
//! `%.lcssa = phi i32` of the 29 constants 0 to 28 into the 29 `i16`
//! words of `LENGTH_BASE`. The checker reads it; the structural check's
//! bound lemma reads the index as one of its constants
//! (`recant_smt::lift_load_phi`), not as free bits; and each near miss
//! (`target32_ir::near_misses_phi32`, the lifter's) gets a bound lemma
//! that Z3 refutes.

use crate::target32::target32_ir::{self, LENGTH_INDEX};
use recant_smt::cert::{Certificate, Claim, Outcome};
use recant_smt::cert_lift::{self, Io};
use recant_smt::llvm_ir::Kind;
use recant_smt::{lift_load, lift_mem, lift_struct, llvm_ir, sim_lift};

/// The workloads' modules that `deflate::length_index` needs as a crate
/// of their own (`target32_ir::deflate_crate`), compiled for RV32IM.
pub(crate) fn deflate32() -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| {
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../recant-workloads/src");
        let src = std::path::Path::new(root)
            .canonicalize()
            .expect("the source");
        let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("smt-deflate-rv32-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("tmpdir");
        let lib = dir.join("lib.rs");
        let text = target32_ir::deflate_crate(src.to_str().expect("utf8"));
        std::fs::write(&lib, text).expect("write the crate root");
        let target = "riscv32im-unknown-none-elf";
        let ir = crate::support::ir::compile_crate_for(
            lib.to_str().expect("utf8"),
            "workloads",
            0,
            target,
        );
        std::fs::remove_dir_all(&dir).ok();
        ir
    })
}

/// RV32IM's `length_index` in a module of its own: its symbol and text.
fn length_index32() -> (String, String) {
    let sym = crate::grammar::symbol(deflate32(), LENGTH_INDEX);
    let (_, m) = target32_ir::small_modules(deflate32())
        .into_iter()
        .find(|(s, _)| *s == sym)
        .expect("the function");
    (sym, m)
}

/// The bound lemma of the one run-time load of the checker's reading of
/// `ir` (`lift_load::lemmas`, the lemmas the structural check gives the
/// load's statement), built from the reading alone.
fn bound_lemma(ir: &str, sym: &str) -> Certificate {
    let f = llvm_ir::read(ir, sym).unwrap_or_else(|e| panic!("{e}"));
    let mut loads = f.blocks.iter().flat_map(|b| &b.insts);
    let load = loads
        .find(|i| matches!(i.kind, Kind::Load { .. }))
        .expect("a run-time load");
    let lemmas = lift_load::lemmas(&f, load).unwrap_or_else(|e| panic!("{e}"));
    let mut bounds = lemmas
        .into_iter()
        .filter(|c| c.name == "lift-rule load bound");
    let b = bounds.next().expect("a bound lemma");
    assert!(bounds.next().is_none(), "one bound lemma");
    b
}

/// The checker reads RV32IM's `length_index`, and the structural check's
/// bound lemma reads its index as a `phi` of constants: free bits `b`
/// with the premise that `b` is one of the 29 constants (a disjunction),
/// claimed below the 29 words; the structural certificate against the
/// lifter's lift holds that lemma. Each near miss is read too (the
/// reading bounds no index), and its lemma holds the changed constant
/// (the structural check refuses the lift against it: the `phi`'s copy
/// from that edge is not the lift's). Every
/// other function of the crate that one reader takes, the other takes
/// too. No solver.
#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_the_rv32im_length_index_bound_lemma_reads_a_phi_of_constants() {
    let (sym, m) = length_index32();
    let l = recant_lift::lift(&m, &sym).unwrap_or_else(|e| panic!("{e}"));
    let lemma = bound_lemma(&m, &sym);
    let st = lift_struct::certificate(
        &llvm_ir::read(&m, &sym).expect("read"),
        &l,
        "deflate::length_index",
    );
    let st = st.expect("lift-struct");
    assert!(
        st.lemmas.iter().any(|c| c.query == lemma.query),
        "the structural check's lemma"
    );
    assert!(
        lemma
            .query
            .contains("load bound below 29 on a `phi` of constants"),
        "{}",
        lemma.query
    );
    let premise = "(assert (! (or (= b (_ bv28 32)) (= b (_ bv27 32))";
    assert!(lemma.query.contains(premise), "{}", lemma.query);
    assert!(
        lemma
            .query
            .contains("(= b (_ bv0 32))) :named phi_of_constants))")
    );
    let misses = target32_ir::near_misses_phi32(&m);
    assert_eq!(misses.len(), 2);
    for (nm, k) in misses.iter().zip(["(_ bv29 32)", "(_ bv4294967295 32)"]) {
        let near = bound_lemma(&nm.ir, &sym);
        assert!(near.query.contains(k), "{}: {}", nm.what, near.query);
    }
    // both readers take the same functions of the crate
    let mut both = 0;
    for (s, ir) in target32_ir::small_modules(deflate32()) {
        let lifter = recant_lift::parse::function(&ir, &s).is_ok();
        let checker = llvm_ir::read(&ir, &s).is_ok();
        assert!(checker || !lifter, "{s}: the lifter's reading only");
        both += usize::from(lifter && checker);
    }
    assert!(both > 0);
}

/// RV32IM's `length_index` is certified (#539): `lift-struct` with every
/// lemma (the load's bound on the `phi` of constants among them),
/// `lift-sim`, `lift-mem` and the whole-run `lift` prove; the bound lemma
/// of each near miss's reading is refuted, and the structural check
/// refuses the lift against that reading.
#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_the_rv32im_length_index_is_certified() {
    let z3 = crate::support::z3();
    let (sym, m) = length_index32();
    let l = recant_lift::lift(&m, &sym).unwrap_or_else(|e| panic!("{e}"));
    let f = llvm_ir::read(&m, &sym).unwrap_or_else(|e| panic!("{e}"));
    let what = "deflate::length_index";
    let c = l.checked().expect("checked");
    let st = lift_struct::certificate(&f, &l, what).expect("lift-struct");
    for lemma in &st.lemmas {
        let v = crate::support::prove(&z3, lemma).unwrap_or_else(|e| panic!("{e}"));
        println!("{}: {:?} rlimit {}", lemma.name, v.outcome, v.rlimit);
        assert_eq!(v.outcome, Outcome::Proved, "{}", lemma.name);
    }
    let certs = [
        Ok(st),
        sim_lift::lift(&f, &l, what).map_err(|e| e.to_string()),
        lift_mem::wrapper(&f, &l, what).map_err(|e| e.to_string()),
        cert_lift::lift(&f, &c, &Io::of(&l), what).map_err(|e| e.to_string()),
    ];
    let mut claims = Vec::new();
    for c in certs {
        let c = c.unwrap_or_else(|e| panic!("{e}"));
        let v = crate::support::prove(&z3, &c).unwrap_or_else(|e| panic!("{e}"));
        println!("{:?}: {:?} rlimit {}", c.claim, v.outcome, v.rlimit);
        assert_eq!(v.outcome, Outcome::Proved, "{:?}", c.claim);
        claims.push(c.claim);
    }
    let all = [
        Claim::LiftStruct,
        Claim::LiftSim,
        Claim::LiftMem,
        Claim::Lift,
    ];
    assert_eq!(claims, all);
    for nm in target32_ir::near_misses_phi32(&m) {
        let near_f = llvm_ir::read(&nm.ir, &sym).unwrap_or_else(|e| panic!("{e}"));
        assert!(
            lift_struct::certificate(&near_f, &l, what).is_err(),
            "{}",
            nm.what
        );
        let near = bound_lemma(&nm.ir, &sym);
        let v = crate::support::prove(&z3, &near).unwrap_or_else(|e| panic!("{e}"));
        println!("{}: {:?} rlimit {}", nm.what, v.outcome, v.rlimit);
        assert!(
            matches!(v.outcome, Outcome::Refuted(_)),
            "{}: {:?}",
            nm.what,
            v.outcome
        );
    }
}
