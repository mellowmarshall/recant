use crate::quant_ir::{PATH, REQUANTIZE, WHOLE_MULTIPLIER, WHOLE_REQUANTIZE, ir, near_misses};
use recant_backend::exec::Outcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::{FUEL, Lifted};
use recant_mir::interp::{Stop, run};
use recant_mir::ir::Dir;
use recant_workloads::quant::{Activation, Requant, multiply_by_quantized_multiplier, requantize};

const CASES: [(i32, i32, i32); 19] = [
    (0, i32::MIN, 31),
    (-1, i32::MIN, 31),
    (505, i32::MIN, 20),
    (i32::MIN, i32::MIN, 0),
    (i32::MIN, i32::MAX, -31),
    (i32::MAX, i32::MAX, -31),
    (1, i32::MAX, -1),
    (-1, i32::MAX, -1),
    (1, 1 << 30, 0),
    (-1, 1 << 30, 0),
    ((1 << 30) - 1, i32::MAX, 1),
    (-(1 << 30), i32::MAX, 1),
    (123_456, -987_654_321, 7),
    (3, i32::MAX, -1),
    (-3, i32::MAX, -1),
    (5, 1 << 30, -1),
    (-5, 1 << 30, -1),
    (1, i32::MAX, -32),
    (1, i32::MAX, 32),
];

const XS: [i32; 5] = [0, 1, -1, i32::MIN, i32::MAX];

const MULTIPLIERS: [i32; 6] = [0, i32::MIN, i32::MAX, 1 << 30, -(1 << 30), 1_518_500_250];

const SHIFTS: [i32; 6] = [-31, -1, 0, 1, 15, 31];

fn whole() -> &'static str {
    crate::key_gen_ir::ir(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn variants() -> [(&'static str, &'static str, &'static str, &'static str); 3] {
    [
        (
            "whole crate dbg=0",
            whole(),
            WHOLE_MULTIPLIER,
            WHOLE_REQUANTIZE,
        ),
        ("quant.rs dbg=0", ir(0), PATH, REQUANTIZE),
        ("quant.rs dbg=2", ir(2), PATH, REQUANTIZE),
    ]
}

fn in_contract(x: i32, shift: i32) -> bool {
    let left = shift.max(0);
    (-31..=31).contains(&shift) && i32::try_from(i64::from(x) << left).is_ok()
}

fn stops(f: impl FnOnce() + std::panic::UnwindSafe) -> bool {
    std::panic::catch_unwind(f).is_err()
}

fn multiplier_cases() -> Vec<(Vec<u32>, Option<u32>)> {
    let grid = XS.into_iter().flat_map(|x| {
        MULTIPLIERS
            .into_iter()
            .flat_map(move |m| SHIFTS.into_iter().map(move |s| (x, m, s)))
    });
    let mut stopped = std::collections::BTreeSet::new();
    CASES
        .into_iter()
        .chain(grid)
        .filter(|&(x, m, s)| {
            let ok = in_contract(x, s);
            if !ok && stopped.insert((x, s)) {
                assert!(stops(|| {
                    multiply_by_quantized_multiplier(x, m, s);
                }));
            }
            ok
        })
        .map(|(x, m, s)| {
            let out = multiply_by_quantized_multiplier(x, m, s) as u32;
            (vec![x as u32, m as u32, s as u32], Some(out))
        })
        .collect()
}

fn stores(lift: &Lifted, args: &[u32], output: u32) -> (Vec<u32>, Vec<u32>) {
    let start = lift.store(args);
    let mut end = start.clone();
    end[lift.outputs[0]] = output;
    (start, end)
}

fn golden(lift: &Lifted, cases: &[(Vec<u32>, Option<u32>)], label: &str) {
    assert!(
        !crate::support::has_burn(&lift.module),
        "{label}: zero Burn"
    );
    let mir = lift.checked().expect("check R-MIR");
    let pisa = recant_backend::compile(&mir).expect("compile PISA-T");
    for (args, output) in cases {
        let (start, end) = stores(lift, args, output.unwrap_or_default());
        for (from, to, dir, emu_dir) in [
            (&start, &end, Dir::Forward, EmuDir::Forward),
            (&end, &start, Dir::Backward, EmuDir::Backward),
        ] {
            let label = format!("{label} {args:?} {dir:?}");
            let rmir = run(&mir, dir, FUEL, 64, from);
            let machine = pisa.run(pisa.load(from, emu_dir), 10_000_000);
            match output {
                Some(_) => {
                    assert_eq!(rmir, Ok(to.clone()), "R-MIR {label}");
                    assert_eq!(machine, Outcome::Done(to.clone()), "PISA-T {label}");
                }
                None => {
                    assert_eq!(rmir, Err(Stop::Assert), "R-MIR {label}");
                    assert!(
                        matches!(machine, Outcome::Assert(_)),
                        "PISA-T {label}: {machine:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn multiplier_matches_native_in_both_directions() {
    let cases = multiplier_cases();
    for (label, ir, path, _) in variants() {
        let lift = recant_lift::lift(ir, path).unwrap_or_else(|e| panic!("{label}: {e}"));
        assert_eq!(lift.inputs, [32, 32, 32]);
        assert_eq!(lift.out_widths, [32]);
        assert_eq!(lift.panics.len(), 3);
        assert!(
            !lift.guarded_panics,
            "{label}: mixed panic paths are preconditions"
        );
        golden(&lift, &cases, label);
    }
}

#[test]
fn real_ir_near_misses_are_refused() {
    for (bad, want, _) in near_misses() {
        let err = recant_lift::two64::read(&bad, PATH).unwrap_err();
        assert!(err.to_string().contains(want), "{err}");
        recant_lift::lift(&bad, PATH).expect_err(want);
    }
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs Bend 2 (bun); run with --ignored"]
fn multiplier_runs_on_core_bend() {
    use recant_ast::corebend::Exec;
    use recant_ast::corebend::exec_all;
    use recant_ast::runs::Outcome as Core;

    let lift = recant_lift::lift(ir(0), PATH).expect("lift");
    let program = recant_ast::lower::lower(&lift.program).expect("core terms");
    let (mut execs, mut want) = (Vec::new(), Vec::new());
    for (args, output) in multiplier_cases()
        .into_iter()
        .map(|(args, output)| (args, output.expect("in contract")))
    {
        let (start, end) = stores(&lift, &args, output);
        let exec = |inverse, and_back, start| Exec {
            procs: program.procs.clone(),
            prog: program.prog.clone(),
            inverse,
            and_back,
            fuel: FUEL,
            budget: 64,
            start,
            vars: program.vars,
        };
        execs.push(exec(false, true, start.clone()));
        execs.push(exec(true, false, end.clone()));
        want.push(vec![Core::Ok(end), Core::Ok(start.clone())]);
        want.push(vec![Core::Ok(start)]);
    }
    let core = include_str!("../../../../spec/core/core.bend");
    assert_eq!(
        exec_all(core, &execs, "recant-lift-quant").expect("Bend 2"),
        want
    );
}

fn requantize_cases() -> Vec<(Vec<u32>, Option<u32>)> {
    let relu = Activation::relu;
    let none = Activation::NONE;
    let bounds = Activation { min: -30, max: 50 };
    let bad = Activation { min: 7, max: -5 };
    let listed = [
        (0, i32::MIN, 31, -7, none),
        (0, i32::MAX, 0, 0, relu(0)),
        (18, i32::MAX, -1, 11, none),
        (-18, i32::MAX, -1, -11, none),
        (18, i32::MAX, 1, -11, none),
        (-18, i32::MAX, 1, 11, none),
        (-32, i32::MAX, 0, -12, relu(-12)),
        (32, i32::MAX, 0, 12, relu(12)),
        (-51, i32::MAX, 0, 0, bounds),
        (51, i32::MAX, 0, 0, bounds),
        (23, i32::MAX, 0, 20, bounds),
        (i32::MAX, i32::MAX, 0, 127, none),
        (i32::MIN, i32::MAX, 0, -128, none),
        (i32::MIN, i32::MIN, 0, 0, none),
        (i32::MIN, i32::MAX, -31, -4, none),
        (i32::MAX, i32::MAX, -31, 4, none),
        (9, i32::MAX, 0, 0, bad),
        (1, i32::MAX, -32, 0, none),
        (1, i32::MAX, 32, 0, none),
        (i32::MAX, i32::MAX, 1, 0, none),
    ];
    let accs = [
        (0, i32::MAX, 0),
        (1, i32::MAX, 0),
        (-1, i32::MAX, 0),
        (18, i32::MAX, -1),
        (-18, i32::MAX, -1),
        (i32::MAX, i32::MAX, 0),
        (i32::MIN, i32::MAX, 0),
        (1000, 1 << 30, 3),
        (i32::MIN, i32::MIN, 0),
    ];
    let grid = accs.into_iter().flat_map(|(x, m, s)| {
        [-128, 0, 127].into_iter().flat_map(move |zp| {
            [none, relu(zp), bounds]
                .into_iter()
                .map(move |act| (x, m, s, zp, act))
        })
    });
    listed
        .into_iter()
        .chain(grid)
        .map(|(x, multiplier, shift, zp, act)| {
            let rq = Requant { multiplier, shift };
            let ok = in_contract(x, shift) && act.min <= act.max;
            if !ok {
                assert!(stops(|| {
                    requantize(x, rq, zp, act);
                }));
            }
            (
                vec![
                    x as u32,
                    multiplier as u32,
                    shift as u32,
                    zp as u8 as u32,
                    act.min as u8 as u32,
                    act.max as u8 as u32,
                ],
                ok.then(|| requantize(x, rq, zp, act) as u8 as u32),
            )
        })
        .collect()
}

#[test]
fn requantize_matches_native_in_both_directions() {
    let cases = requantize_cases();
    for (label, ir, _, path) in variants() {
        let lift = recant_lift::lift(ir, path).unwrap_or_else(|err| panic!("{label}: {err}"));
        assert_eq!(lift.inputs, [32, 32, 32, 8, 8, 8]);
        assert_eq!(lift.out_widths, [8]);
        assert_eq!(lift.panics.len(), 1);
        assert_eq!(lift.callees.len(), 1);
        assert_eq!(lift.callees[0].lifted.panics.len(), 3);
        assert!(
            lift.callees[0].lifted.guarded_panics,
            "{label}: callee guards"
        );
        golden(&lift, &cases, label);
    }
}

#[test]
fn whole_crate_near_misses_are_refused_by_name() {
    for nm in crate::quant_ir::whole_near_misses(whole()) {
        let err = recant_lift::two64::read(&nm.ir, nm.path).expect_err(nm.what);
        assert!(err.to_string().contains(&nm.want), "{}: {err}", nm.what);
        recant_lift::lift(&nm.ir, nm.path).expect_err(nm.what);
    }
}

#[test]
fn whole_crate_mutants_lift_and_disagree_with_native() {
    let (multiplier, requantize) = (multiplier_cases(), requantize_cases());
    for (what, path, bad) in crate::quant_ir::whole_mutants(whole()) {
        let lift = recant_lift::lift(&bad, path).unwrap_or_else(|e| panic!("{what}: {e}"));
        let mir = lift.checked().expect("check R-MIR");
        let cases = if path == WHOLE_MULTIPLIER {
            &multiplier
        } else {
            &requantize
        };
        let differs = cases.iter().filter(|(args, output)| {
            let (start, end) = stores(&lift, args, output.unwrap_or_default());
            let got = run(&mir, Dir::Forward, FUEL, 64, &start);
            match output {
                Some(_) => matches!(got, Ok(ref s) if s != &end),
                None => got != Err(Stop::Assert),
            }
        });
        assert!(differs.count() > 0, "{what}: agrees with native");
    }
}

#[test]
fn requantize_real_ir_near_misses_are_refused() {
    use crate::quant_ir::requantize_near_misses;
    for dbg in [0, 2] {
        for (label, bad) in requantize_near_misses(dbg) {
            recant_lift::two64::read(&bad, REQUANTIZE).expect_err(label);
            recant_lift::lift(&bad, REQUANTIZE).expect_err(label);
        }
    }
}

#[test]
fn requantize_reads_nsw_truncation_and_smax_range() {
    use crate::quant_ir::requantize_edit;
    for dbg in [0, 2] {
        let with_nsw = requantize_edit(dbg, "trunc i64 %max.self.i", "trunc nsw i64 %max.self.i");
        recant_lift::lift(&with_nsw, REQUANTIZE).expect("trunc nsw");
        let with_max = ir(dbg).replace("@llvm.smin.i64", "@llvm.smax.i64");
        recant_lift::lift(&with_max, REQUANTIZE).expect("smax with ranges");
    }
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs Bend 2 (bun); run with --ignored"]
fn requantize_runs_on_core_bend() {
    use recant_ast::corebend::Exec;
    use recant_ast::corebend::exec_all;
    use recant_ast::runs::Outcome as Core;

    for dbg in [0, 2] {
        let lift = recant_lift::lift(ir(dbg), REQUANTIZE).expect("lift requantize");
        let program = recant_ast::lower::lower(&lift.program).expect("core terms");
        let (mut execs, mut want) = (Vec::new(), Vec::new());
        for (args, output) in requantize_cases() {
            let (start, end) = stores(&lift, &args, output.unwrap_or_default());
            let exec = |inverse, and_back, start| Exec {
                procs: program.procs.clone(),
                prog: program.prog.clone(),
                inverse,
                and_back,
                fuel: FUEL,
                budget: 64,
                start,
                vars: program.vars,
            };
            execs.push(exec(false, output.is_some(), start.clone()));
            execs.push(exec(true, false, end.clone()));
            if output.is_some() {
                want.push(vec![Core::Ok(end), Core::Ok(start.clone())]);
                want.push(vec![Core::Ok(start)]);
            } else {
                want.extend([
                    vec![Core::Stop("SAssert".into())],
                    vec![Core::Stop("SAssert".into())],
                ]);
            }
        }
        let core = include_str!("../../../../spec/core/core.bend");
        assert_eq!(
            exec_all(core, &execs, "recant-lift-requantize").expect("Bend 2"),
            want
        );
    }
}

#[test]
fn requantize_panic_store_checks_constant_definition() {
    use crate::quant_ir::panic_store_constants;
    for dbg in [0, 2] {
        let [valid, invalid] = panic_store_constants(dbg);
        recant_lift::lift(&valid, REQUANTIZE).expect("panic store references a constant");
        let error = recant_lift::two64::read(&invalid, REQUANTIZE).expect_err("mutable panic data");
        assert!(
            error
                .to_string()
                .contains("invalid panic store symbol @panic_data"),
            "{error}"
        );
        recant_lift::lift(&invalid, REQUANTIZE).expect_err("mutable panic data");
    }
}
