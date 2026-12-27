//! Independent checker, dual-reader parity, near-miss refusal, semantic mutant
//! refutation, PISA-T mutant, and cold Z3 5.3.3 proof suite for untouched
//! production `recant_workloads::qgemm::OutputQuant::channel` and
//! `recant_workloads::qgemm::OutputQuant::apply` on RV32IM (#1488).

use crate::support::{prove, z3};
use crate::{output_quant_ir, output_quant_near};
use recant_backend::compile_mem;
use recant_emu::isa::Instr;
use recant_lift::Lifted;
use recant_mir::wf;
use recant_smt::backend_cert;
use recant_smt::cert::{Certificate, Claim, Outcome, Verdict};
use recant_smt::cert_cache::Cache;
use recant_smt::cert_lift::{self, Io};
use recant_smt::cert_split;
use recant_smt::lift_mem;
use recant_smt::lift_struct;
use recant_smt::llvm_ir::{self, Func};
use recant_smt::lower_cert;
use recant_smt::rmir::Target;
use recant_smt::sim_backend;
use recant_smt::sim_invert;
use recant_smt::sim_lift;
use recant_smt::sim_lower;
use recant_smt::solver::{ATTEMPT_RLIMIT, Z3};
use std::time::Instant;

fn whole_dbg0() -> &'static str {
    output_quant_ir::whole_dbg0(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn whole_dbg2() -> &'static str {
    output_quant_ir::whole_dbg2(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn both(ir: &str, sym: &str, cap: u32) -> (output_quant_ir::OqInfo, Func, Lifted) {
    let info = output_quant_ir::inspect(ir, sym);
    let spec = info.spec();
    let f = llvm_ir::read_with(ir, sym, &[(&spec, cap)])
        .unwrap_or_else(|e| panic!("checker `{sym}`: {e}"));
    let l = recant_lift::lift_with(ir, sym, &[(&spec, cap)])
        .unwrap_or_else(|e| panic!("lifter `{sym}`: {e}"));
    (info, f, l)
}

fn certs_for(
    f: &Func,
    l: &Lifted,
    is_apply: bool,
    label: &str,
) -> Vec<(&'static str, Certificate)> {
    let c_lift = l.checked().expect("checked scalar");
    let w = l.memory.as_ref().expect("wrapped memory");
    let c_mem = wf::check(&w.module).expect("checked mem");
    let core_prog = recant_ast::lower::lower(&w.program).expect("core terms");
    let p = compile_mem(&c_mem, w.msize()).expect("compiles");
    let fwd = sim_backend::fallbacks(&c_mem, &p, false).expect("fwd fallbacks");
    let bwd = sim_backend::backward_fallbacks(&c_mem, &p).expect("bwd fallbacks");
    let want_fwd = if is_apply { (4, 0, 0, 0) } else { (0, 0, 0, 0) };
    assert_eq!(
        (fwd.spans, fwd.paths, fwd.links, fwd.transfers),
        want_fwd,
        "{label}: forward backend fallbacks"
    );
    assert_eq!(
        (bwd.spans, bwd.paths, bwd.links, bwd.transfers),
        (0, 0, 0, 0),
        "{label}: zero backward backend fallbacks"
    );
    eprintln!("FALLBACKS {label}: fwd={want_fwd:?} bwd=(0, 0, 0, 0)");
    let mut out = vec![
        (
            "lift",
            cert_lift::lift(f, &c_lift, &Io::of(l), label).expect("lift"),
        ),
        ("lift-sim", sim_lift::lift(f, l, label).expect("lift-sim")),
        (
            "lift-struct",
            lift_struct::certificate(f, l, label).expect("lift-struct"),
        ),
        (
            "lift-mem",
            lift_mem::wrapper(f, l, label).expect("lift-mem"),
        ),
        (
            "invert-sim",
            sim_invert::invert(&c_mem, Target::Main, label).expect("invert-sim"),
        ),
        (
            "lower-sim",
            sim_lower::lower_sim(&core_prog, &c_mem, Target::Main, label).expect("lower-sim"),
        ),
        (
            "backend-sim",
            sim_backend::backend(&c_mem, &p, label).expect("backend-sim"),
        ),
        (
            "backend-back-sim",
            sim_backend::backend_back(&c_mem, &p, &format!("{label} back"))
                .expect("backend-back-sim"),
        ),
    ];
    if !is_apply {
        out.push((
            "lower",
            lower_cert::lower(&core_prog, &c_mem, Target::Main, label).expect("lower"),
        ));
        out.push((
            "backend",
            backend_cert::backend(&c_mem, &p, label).expect("backend"),
        ));
        out.push((
            "backend-back",
            backend_cert::backend_back(&p, label).expect("backend-back"),
        ));
    }
    out
}

fn same_cert(a: &Certificate, b: &Certificate) {
    assert_eq!(a.lemmas.len(), b.lemmas.len(), "{}", a.name);
    assert_eq!((&a.name, &a.query), (&b.name, &b.query));
    for (x, y) in a.lemmas.iter().zip(&b.lemmas) {
        same_cert(x, y);
    }
}

fn mutate_one_pisa_instr(p: &mut recant_backend::Compiled) -> String {
    for word in &mut p.program.machine.prog {
        match recant_emu::encoding::decode(*word) {
            Instr::Addi { d, imm } if imm != 0 => {
                let next = imm.wrapping_add(1);
                *word = recant_emu::encoding::encode(Instr::Addi { d, imm: next });
                return format!("Addi d={d} imm={imm}->{next}");
            }
            Instr::Xori { d, imm } if imm != 0 => {
                let next = imm ^ 1;
                *word = recant_emu::encoding::encode(Instr::Xori { d, imm: next });
                return format!("Xori d={d} imm={imm}->{next}");
            }
            Instr::Xor { d, s } if d != s => {
                *word = recant_emu::encoding::encode(Instr::Xor { d, s: d });
                return format!("Xor d={d} s={s}->{d}");
            }
            _ => {}
        }
    }
    panic!("no mutable PISA-T instruction found")
}

#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_output_quant_dual_readers_near_misses_and_mutants() {
    let (ir0, ir2) = (whole_dbg0(), whole_dbg2());
    let mut total_certs = 0usize;
    for (tag, ir) in [("dbg0", ir0), ("dbg2", ir2)] {
        let (csym, asym) = (
            output_quant_ir::channel_sym(ir),
            output_quant_ir::apply_sym(ir),
        );
        for (kind, sym, is_apply) in [
            ("OutputQuant::channel", csym.as_str(), false),
            ("OutputQuant::apply", asym.as_str(), true),
        ] {
            let label = format!("{tag} {kind}");
            let (info, f, l) = both(ir, sym, 16);
            let want_rets = if is_apply { vec![8] } else { vec![32, 32] };
            assert_eq!(
                (&f.rets, &l.out_widths),
                (&want_rets, &want_rets),
                "{label}"
            );
            assert_eq!(
                (f.callees.len(), l.callees.len()),
                (usize::from(is_apply), usize::from(is_apply))
            );
            assert_eq!((f.slices.len(), l.slices.len()), (1, 1));
            assert_eq!(
                (&f.slices[0].ptr, &f.slices[0].len, f.slices[0].capacity),
                (&info.spec(), &info.len_ssa, 16)
            );
            let fm = f.memory.as_ref().expect("checker memory");
            let lm = &l.memory.as_ref().expect("lifter memory").memory;
            assert_eq!(
                (
                    fm.arrays.len(),
                    fm.arrays[0].base,
                    fm.arrays[1].len(),
                    fm.msize
                ),
                (2, 0, 32, lm.msize())
            );

            let certs_a = certs_for(&f, &l, is_apply, &label);
            let certs_b = certs_for(&f, &l, is_apply, &label);
            assert_eq!(certs_a.len(), if is_apply { 8 } else { 11 });
            for ((_, a), (_, b)) in certs_a.iter().zip(&certs_b) {
                same_cert(a, b);
            }
            let len_p = if is_apply { "p2" } else { "p1" };
            let unit = fm.arrays[0].width / 8;
            assert!(
                certs_a[0]
                    .1
                    .query
                    .contains(&format!(":named pre_slice_{len_p}"))
                    && certs_a[0].1.query.contains("(_ bv16 32)")
            );
            assert!(
                certs_a[1]
                    .1
                    .query
                    .contains(&format!(":named pre_e_slice_{len_p}"))
                    && certs_a[1].1.query.contains("(_ bv16 32)")
            );
            assert!(
                certs_a[2]
                    .1
                    .lemmas
                    .iter()
                    .any(|c| c.name == "lift-rule slice load bound")
            );
            assert!(
                certs_a[3].1.query.contains(":named pre_slice_word_0")
                    && certs_a[3].1.query.contains(&format!(
                        "(bvule (select m (_ bv{} 32)) (_ bv16 32))",
                        info.len_off / unit
                    ))
            );
            total_certs += certs_a.len();
        }
    }
    assert_eq!(total_certs, 38, "22 channel + 16 apply deterministic certs");

    let (csym, asym) = (
        output_quant_ir::channel_sym(ir0),
        output_quant_ir::apply_sym(ir0),
    );
    let (_, fc, lc) = both(ir0, &csym, 16);
    let (_, fa, la) = both(ir0, &asym, 16);
    for (tag, f, l) in [("channel", &fc, &lc), ("apply", &fa, &la)] {
        let mut no_p = l.clone();
        no_p.panics.clear();
        assert!(
            lift_struct::certificate(f, &no_p, tag)
                .expect_err("no panics")
                .contains("guarded panics")
        );
        let mut no_s = l.clone();
        no_s.slices.clear();
        assert!(
            lift_struct::certificate(f, &no_s, tag)
                .expect_err("no slices")
                .contains("slice preconditions")
        );
    }

    let misses = output_quant_near::near_misses(ir0);
    assert_eq!(misses.len(), 44);
    for m in &misses {
        let opts: Vec<(&str, u32)> = m
            .spec
            .as_deref()
            .map(|s| vec![(s, m.cap)])
            .unwrap_or_default();
        let e = llvm_ir::read_with(&m.ir, &m.sym, &opts)
            .expect_err(&format!("checker must refuse `{}`", m.what));
        assert!(
            e.contains(m.checker),
            "near miss `{}`: expected `{}` in `{e}`",
            m.what,
            m.checker
        );
    }

    let muts = output_quant_ir::mutants(ir0);
    assert_eq!(muts.len(), 6);
    for m in &muts {
        let f_ref = if m.is_apply { &fa } else { &fc };
        let l_mut = recant_lift::lift_with(&m.ir, &m.sym, &[(&m.spec, 16)])
            .unwrap_or_else(|e| panic!("mutant `{}` must lift: {e}", m.what));
        lift_struct::certificate(f_ref, &l_mut, m.what).expect_err("must fail lift-struct");
        let c_mut = l_mut.checked().expect("mutant checked");
        if !m.is_apply {
            same_cert(
                &cert_lift::lift(f_ref, &c_mut, &Io::of(&l_mut), m.what).expect("lift"),
                &cert_lift::lift(f_ref, &c_mut, &Io::of(&l_mut), m.what).expect("lift"),
            );
            same_cert(
                &sim_lift::lift(f_ref, &l_mut, m.what).expect("lift-sim"),
                &sim_lift::lift(f_ref, &l_mut, m.what).expect("lift-sim"),
            );
        } else {
            let le = format!(
                "{:?}",
                cert_lift::lift(f_ref, &c_mut, &Io::of(&l_mut), m.what).unwrap_err()
            );
            let se = format!("{:?}", sim_lift::lift(f_ref, &l_mut, m.what).unwrap_err());
            assert!(
                le.contains("a call with no structurally checked site"),
                "{le}"
            );
            assert!(
                se.contains("a guarded call with no structurally checked site"),
                "{se}"
            );
        }
    }
}

fn cex_params<V: std::fmt::Debug>(cex: &[(String, V)]) -> Vec<(&str, &V)> {
    cex.iter()
        .filter(|(k, _)| k.starts_with("e_p") || k.starts_with('p') || k.starts_with('x'))
        .map(|(k, v)| (k.as_str(), v))
        .collect()
}

fn prove_cert(s: &Z3, cert: &Certificate, is_apply: bool) -> Verdict {
    if is_apply && matches!(cert.claim, Claim::LiftSim | Claim::LowerSim) {
        cert_split::prove_in(s, &Cache::standard(), cert, ATTEMPT_RLIMIT)
            .unwrap_or_else(|e| panic!("{} {:?}: {e}", cert.name, cert.claim))
    } else if is_apply && cert.claim == Claim::InvertSim {
        cert_split::prove_by_parts_in(s, &Cache::standard(), cert, ATTEMPT_RLIMIT)
            .unwrap_or_else(|e| panic!("{} {:?}: {e}", cert.name, cert.claim))
            .0
    } else {
        prove(s, cert).unwrap_or_else(|e| panic!("{} {:?}: {e}", cert.name, cert.claim))
    }
}

fn assert_refuted(v: &Verdict, label: &str) {
    let Outcome::Refuted(c) = &v.outcome else {
        panic!("{label} must refute, got {:?}", v.outcome);
    };
    println!(
        "REFUTED {label}: {:.3} s, rlimit {}, cex {:?}",
        v.secs,
        v.rlimit,
        cex_params(c)
    );
}

#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_output_quant_proves_all_certs_and_refutes_mutants_on_cold_z3() {
    let t0 = Instant::now();
    let s = z3();
    let (ir0, ir2) = (whole_dbg0(), whole_dbg2());
    let mut proved = 0usize;

    for (tag, ir) in [("dbg0", ir0), ("dbg2", ir2)] {
        let (csym, asym) = (
            output_quant_ir::channel_sym(ir),
            output_quant_ir::apply_sym(ir),
        );
        for (kind, sym, is_apply) in [
            ("OutputQuant::channel", csym.as_str(), false),
            ("OutputQuant::apply", asym.as_str(), true),
        ] {
            let label = format!("{tag} {kind}");
            let (_, f, l) = both(ir, sym, 16);
            for (cname, cert) in certs_for(&f, &l, is_apply, &label) {
                let v = prove_cert(&s, &cert, is_apply);
                assert!(
                    matches!(v.outcome, Outcome::Proved),
                    "{label} {cname}: {:?}",
                    v.outcome
                );
                println!(
                    "PROVED {label} {cname}: {:.3} s, rlimit {}",
                    v.secs, v.rlimit
                );
                proved += 1;
            }
        }
    }
    assert_eq!(proved, 38);

    let (csym, asym) = (
        output_quant_ir::channel_sym(ir0),
        output_quant_ir::apply_sym(ir0),
    );
    for (kind, sym, is_apply) in [
        ("OutputQuant::channel", csym.as_str(), false),
        ("OutputQuant::apply", asym.as_str(), true),
    ] {
        let (_, f6, l6) = both(ir0, sym, 6);
        let c6 = l6.checked().expect("checked cap6");
        for (cname, cert) in [
            (
                "lift",
                cert_lift::lift(&f6, &c6, &Io::of(&l6), "cap6").expect("lift"),
            ),
            (
                "lift-sim",
                sim_lift::lift(&f6, &l6, "cap6").expect("lift-sim"),
            ),
            (
                "lift-struct",
                lift_struct::certificate(&f6, &l6, "cap6").expect("lift-struct"),
            ),
            (
                "lift-mem",
                lift_mem::wrapper(&f6, &l6, "cap6").expect("lift-mem"),
            ),
        ] {
            let v = prove_cert(&s, &cert, is_apply);
            assert!(
                matches!(v.outcome, Outcome::Proved),
                "cap6 {kind} {cname}: {:?}",
                v.outcome
            );
            println!(
                "PROVED dbg0 {kind} cap=6 {cname}: {:.3} s, rlimit {}",
                v.secs, v.rlimit
            );
            proved += 1;
        }
    }
    assert_eq!(proved, 46);

    let (_, fc, lc) = both(ir0, &csym, 16);
    let (_, fa, la) = both(ir0, &asym, 16);
    for (kind, f, l, is_apply, p_var) in [
        ("OutputQuant::channel", &fc, &lc, false, "p1"),
        ("OutputQuant::apply", &fa, &la, true, "p2"),
    ] {
        let cc = l.checked().expect("checked");
        let mut dl = cert_lift::lift(f, &cc, &Io::of(l), "drop-pre").expect("lift");
        let nl = format!("(bvule {p_var} (_ bv16 32))");
        assert!(dl.query.contains(&nl));
        dl.query = dl.query.replace(&nl, "true");
        assert_refuted(
            &prove(&s, &dl).expect("z3 drop-pre"),
            &format!("{kind} dropped pre_slice lift"),
        );

        let mut ds = sim_lift::lift(f, l, "drop-pre-sim").expect("lift-sim");
        let ns = format!("(bvule e_{p_var} (_ bv16 32))");
        assert!(ds.query.contains(&ns));
        ds.query = ds.query.replace(&ns, "true");
        assert_refuted(
            &prove_cert(&s, &ds, is_apply),
            &format!("{kind} dropped pre_slice lift-sim"),
        );
    }

    for m in output_quant_ir::mutants(ir0) {
        let f_ref = if m.is_apply { &fa } else { &fc };
        let l_mut = recant_lift::lift_with(&m.ir, &m.sym, &[(&m.spec, 16)]).expect("mutant lifts");
        let struct_err = lift_struct::certificate(f_ref, &l_mut, m.what).unwrap_err();
        let c_mut = l_mut.checked().expect("mutant checked");
        match cert_lift::lift(f_ref, &c_mut, &Io::of(&l_mut), m.what) {
            Ok(cert) => assert_refuted(
                &prove(&s, &cert).expect("z3 mut lift"),
                &format!("mutant `{}` lift", m.what),
            ),
            Err(e) => {
                assert!(m.is_apply);
                println!(
                    "REFUSED mutant `{}` lift structurally ({e:?}) [lift-struct: {struct_err}]",
                    m.what
                );
            }
        }
        match sim_lift::lift(f_ref, &l_mut, m.what) {
            Ok(cert) => assert_refuted(
                &prove_cert(&s, &cert, m.is_apply),
                &format!("mutant `{}` lift-sim", m.what),
            ),
            Err(e) => {
                assert!(m.is_apply);
                println!("REFUSED mutant `{}` lift-sim structurally ({e:?})", m.what);
            }
        }
    }

    let mut clamp = fa
        .groups
        .iter()
        .find(|g| matches!(&g.wide.kind, llvm_ir::Kind::Intrinsic(op, _) if op == "smin"))
        .expect("apply wrapping-range smin")
        .clone();
    if let llvm_ir::Kind::Intrinsic(op, _) = &mut clamp.wide.kind {
        *op = "smax".into();
    }
    let vc = prove(
        &s,
        &recant_smt::lift_two64::lemma(&clamp).expect("clamp lemma"),
    )
    .expect("z3 clamp");
    assert_refuted(&vc, "mutant `apply: smin -> smax on wrapping range`");

    for (kind, l) in [("OutputQuant::channel", &lc), ("OutputQuant::apply", &la)] {
        let w = l.memory.as_ref().expect("memory");
        let c_mem = wf::check(&w.module).expect("checked");
        let mut bad_p = compile_mem(&c_mem, w.msize()).expect("compiles");
        let desc = mutate_one_pisa_instr(&mut bad_p);
        match sim_backend::backend(&c_mem, &bad_p, "mutated-pisa") {
            Err(why) => println!("REFUSED {kind} PISA-T mutant ({desc}) by backend-sim: {why}"),
            Ok(cert) => assert_refuted(
                &prove(&s, &cert).expect("z3 pisa"),
                &format!("{kind} PISA-T mutant ({desc})"),
            ),
        }
    }
    println!("TOTAL_Z3_SECS: {:.2}", t0.elapsed().as_secs_f64());
}
