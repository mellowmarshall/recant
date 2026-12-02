use recant_backend::{
    compile_mem,
    exec::Outcome,
    ranges::{self, Fact},
};
use recant_emu::machine::Dir;
use recant_mir::{
    ir::{BinOp, Expr, Instr, Module},
    wf,
};
use std::sync::Arc;

const NATIVE: [(&str, &str, u32, usize, usize); 4] = [
    (
        "fir",
        include_str!("../../../../spec/lang/examples/scoped/fir.rc"),
        4,
        2,
        115,
    ),
    (
        "pid_struct",
        include_str!("../../../../spec/lang/examples/scoped/pid_struct.rc"),
        161,
        2,
        967,
    ),
    (
        "ekf_1d_q16",
        include_str!("../../../../spec/lang/examples/scoped/ekf_1d_q16.rc"),
        50,
        2,
        802,
    ),
    (
        "iir_biquad_q14",
        include_str!("../../../../spec/lang/examples/scoped/iir_biquad_q14.rc"),
        12,
        8,
        1399,
    ),
];

#[test]
fn offset_ranges_on_real_kernels() {
    for (name, src, size, removed, before) in NATIVE {
        let m = crate::backend_range::native_module(src);
        let c = recant_mir::wf::check(&m).unwrap();
        let p = compile_mem(&c, size).unwrap();
        assert_eq!(crate::backend_range::guarded(&p), 0, "{name}");
        println!("{name} words {before} -> {}", p.program.machine.prog.len());
        assert_eq!(
            before - p.program.machine.prog.len(),
            14 * removed,
            "{name}"
        );
        recant_smt::backend_struct::check(&c, &p).unwrap();
        for run in recant_syntax::runs::runs(src).unwrap() {
            let recant_syntax::runs::Outcome::Ok(end) = run.want else {
                continue;
            };

            for (direction, mir, from, to) in [
                (Dir::Forward, recant_mir::ir::Dir::Forward, &run.start, &end),
                (
                    Dir::Backward,
                    recant_mir::ir::Dir::Backward,
                    &end,
                    &run.start,
                ),
            ] {
                assert_eq!(
                    recant_mir::interp::run(&c, mir, run.fuel, run.budget, from),
                    Ok(to.clone())
                );
                let mut steps = 0;
                assert_eq!(
                    p.run_seen(p.load(from, direction), 10_000_000, |_| steps += 1),
                    Outcome::Done(to.clone())
                );
                println!("{name} {direction:?} {steps} steps");
            }
        }
    }
}

#[test]
#[ignore = "needs Z3"]
fn offset_ranges_are_certified() {
    for (name, src, size, _, _) in NATIVE {
        let m = crate::backend_range::native_module(src);
        let c = recant_mir::wf::check(&m).unwrap();
        let p = compile_mem(&c, size).unwrap();
        for (cert, outcome) in crate::backend_range::both(&c, &p, name) {
            println!("{name} {cert} {outcome:?}");
            assert!(
                matches!(outcome, recant_smt::cert::Outcome::Proved),
                "{name} {cert} {outcome:?}"
            );
        }
    }
}

fn fir_offset() -> (Module, ranges::Ranged) {
    let (_, src, size, _, _) = NATIVE[0];
    let mut m = crate::backend_range::native_module(src);
    let p = compile_mem(&wf::check(&m).unwrap(), size).unwrap();
    let (k, j) = p.unmasked[0];
    let Instr::Mem { addr, .. } = &mut Arc::make_mut(&mut m.main.blocks[k]).body[j] else {
        panic!("FIR access")
    };
    *addr = Expr::Bin(BinOp::Add, Box::new(addr.clone()), Box::new(Expr::Lit(1)));
    (m, (p.facts, p.unmasked))
}

#[test]
fn range_off_by_one_keeps_the_guard() {
    let (m, r) = fir_offset();
    let c = wf::check(&m).unwrap();
    let p = compile_mem(&c, 4).unwrap();
    assert!(!p.unmasked.contains(&r.1[0]));
    assert_eq!(crate::backend_range::guarded(&p), 1);
    let bad = ranges::forged(&c, 4, &[], r, vec![]).unwrap();
    assert!(recant_smt::backend_struct::check(&c, &bad).is_err());
    let start = [0; 7];
    assert_eq!(
        recant_mir::interp::run(&c, recant_mir::ir::Dir::Forward, 10, 8, &start),
        Err(recant_mir::interp::Stop::Mem)
    );
    let Outcome::Trap(t, machine) = p.run(p.load(&start, Dir::Forward), 10_000) else {
        panic!("FIR must stop at index four")
    };
    assert_eq!(
        p.core_stop(t, &machine),
        Some(recant_mir::interp::Stop::Mem)
    );
}

#[test]
fn range_iir_subtraction_cannot_wrap_below_zero() {
    let (_, src, size, _, _) = NATIVE[3];
    let original = crate::backend_range::native_module(src);
    let p = compile_mem(&wf::check(&original).unwrap(), size).unwrap();
    let m = crate::backend_range::edited(src, &[("mem (%277 - 1)", "mem (%277 - 3)")]);
    let c = wf::check(&m).unwrap();
    let guarded = compile_mem(&c, size).unwrap();
    assert_eq!(crate::backend_range::guarded(&guarded), 1);
    let forged = ranges::forged(&c, size, &[], (p.facts, p.unmasked), p.called).unwrap();
    assert!(recant_smt::backend_struct::check(&c, &forged).is_err());
    let r = recant_syntax::runs::runs(src).unwrap().remove(0);
    assert_eq!(
        recant_mir::interp::run(&c, recant_mir::ir::Dir::Forward, r.fuel, r.budget, &r.start),
        Err(recant_mir::interp::Stop::Mem)
    );
    let Outcome::Trap(t, machine) = guarded.run(guarded.load(&r.start, Dir::Forward), 1_000_000)
    else {
        panic!("IIR index must wrap at sample two")
    };
    assert_eq!(
        guarded.core_stop(t, &machine),
        Some(recant_mir::interp::Stop::Mem)
    );
}

#[test]
#[ignore = "needs Z3"]
fn range_forged_counter_bound_is_refuted() {
    let (m, mut r) = fir_offset();
    let (b, _) = r.1[0];
    let f = r.0[b]
        .iter_mut()
        .find(|f| matches!(f, Fact::OffsetBelow(_, 0, 4)))
        .unwrap();
    let Fact::OffsetBelow(_, _, n) = f else {
        unreachable!()
    };
    *n = 3;
    let c = wf::check(&m).unwrap();
    let bad = ranges::forged(&c, 4, &[], r, vec![]).unwrap();
    recant_smt::backend_struct::check(&c, &bad).unwrap();
    for (name, outcome) in crate::backend_range::both(&c, &bad, "FIR offset") {
        assert!(
            matches!(outcome, recant_smt::cert::Outcome::Refuted(_)),
            "{name}: {outcome:?}"
        );
    }
}

#[test]
#[ignore = "needs Bend 2"]
fn opt_in_range_kernels_on_core_bend() {
    for (name, src, _, _, _) in NATIVE {
        let p = recant_syntax::parse(src).unwrap();
        let terms = recant_syntax::lower::lower(&p).unwrap();
        let mut cases = Vec::new();
        let mut expected = Vec::new();
        for r in recant_syntax::runs::runs(src).unwrap() {
            if let recant_syntax::runs::Outcome::Ok(end) = r.want {
                cases.push(recant_syntax::corebend::Exec {
                    procs: terms.procs.clone(),
                    prog: terms.prog.clone(),
                    vars: terms.vars,
                    inverse: false,
                    and_back: true,
                    fuel: r.fuel,
                    budget: r.budget,
                    start: r.start.clone(),
                });
                use recant_syntax::runs::Outcome::Ok as Done;
                expected.push(vec![Done(end), Done(r.start)]);
            }
        }
        assert_eq!(
            recant_syntax::corebend::exec_all(
                include_str!("../../../../spec/core/core.bend"),
                &cases,
                &format!("offset-ranges-{name}")
            )
            .unwrap(),
            expected,
            "{name}"
        );
    }
}

fn fir_without_reverse_bound() -> Module {
    use recant_mir::ir::{Link, Region};
    let allow = |cond: &Expr, n| {
        let Expr::Bin(BinOp::Eq, v, _) = cond else {
            unreachable!()
        };
        let extra = Expr::Bin(BinOp::Eq, v.clone(), Box::new(Expr::Lit(n)));
        Expr::Bin(BinOp::Or, Box::new(cond.clone()), Box::new(extra))
    };
    let mut m = crate::backend_range::native_module(NATIVE[0].1);
    let mut after_exit = false;
    for block in &mut m.main.blocks {
        let b = Arc::make_mut(block);
        if let Link::Fork(f) = &mut b.tail
            && f.region == Region::Loop
            && matches!(f.cond, Expr::Bin(BinOp::Eq, ..))
        {
            f.cond = allow(&f.cond, 4);
            after_exit = true;
        }
        if after_exit
            && let Link::Fork(f) = &mut b.head
            && f.region == Region::If
            && matches!(f.cond, Expr::Bin(BinOp::Eq, ..))
        {
            f.cond = allow(&f.cond, 7);
        }
    }
    m
}

#[test]
#[ignore = "needs Z3"]
fn range_forged_guard_elision_from_an_arbitrary_end_is_refuted() {
    let original = crate::backend_range::native_module(NATIVE[0].1);
    let p = compile_mem(&wf::check(&original).unwrap(), 4).unwrap();
    let m = fir_without_reverse_bound();
    let c = wf::check(&m).unwrap();
    let bad = ranges::forged(&c, 4, &[], (p.facts, p.unmasked), vec![]).unwrap();
    recant_smt::backend_struct::check(&c, &bad).unwrap();
    for (name, outcome) in crate::backend_range::both(&c, &bad, "FIR reverse bound") {
        assert!(
            matches!(outcome, recant_smt::cert::Outcome::Refuted(_)),
            "{name}: {outcome:?}"
        );
    }
}

#[test]
fn range_missing_reverse_check_keeps_fir_guards() {
    let m = fir_without_reverse_bound();
    let c = wf::check(&m).unwrap();
    let p = compile_mem(&c, 4).unwrap();
    assert_eq!(crate::backend_range::guarded(&p), 2);
    let store = [0, 7, 0, 1, 2, 3, 4];
    assert_eq!(
        recant_mir::interp::run(&c, recant_mir::ir::Dir::Backward, 10, 8, &store),
        Err(recant_mir::interp::Stop::Mem)
    );
    let Outcome::Trap(t, machine) = p.run(p.load(&store, Dir::Backward), 10_000) else {
        panic!("missing backward bound")
    };
    assert_eq!(
        p.core_stop(t, &machine),
        Some(recant_mir::interp::Stop::Mem)
    );
    let original = crate::backend_range::native_module(NATIVE[0].1);
    let good = compile_mem(&wf::check(&original).unwrap(), 4).unwrap();
    let mut forged = vec![Vec::new(); m.main.blocks.len()];
    for &(k, _) in &good.unmasked {
        forged[k] = vec![Fact::Below(1, 4)];
    }
    let bad = ranges::forged(&c, 4, &[], (forged, good.unmasked), vec![]).unwrap();
    recant_smt::backend_struct::check(&c, &bad).unwrap();
    let cert = recant_smt::sim_backend::backend_back(&c, &bad, "FIR unguarded").unwrap();
    assert!(cert.query.contains("(declare-const rev_range_"));
}
