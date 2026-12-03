use crate::quant_ir::{PATH, ir, near_misses};
use recant_backend::exec::Outcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::{FUEL, Lifted};
use recant_mir::{interp::run, ir::Dir};
use recant_workloads::quant::multiply_by_quantized_multiplier;

const CASES: [(i32, i32, i32); 12] = [
    (0, i32::MIN, 31),
    (-1, i32::MIN, 31),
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
];

fn multiplier_cases() -> impl Iterator<Item = (Vec<u32>, u32)> {
    CASES.into_iter().map(|(x, m, s)| {
        (
            vec![x as u32, m as u32, s as u32],
            multiply_by_quantized_multiplier(x, m, s) as u32,
        )
    })
}

fn stores(lift: &Lifted, args: &[u32], output: u32) -> (Vec<u32>, Vec<u32>) {
    let start = lift.store(args);
    let mut end = start.clone();
    end[lift.outputs[0]] = output;
    (start, end)
}

fn check(dbg: u8) {
    let lift = recant_lift::lift(ir(dbg), PATH).unwrap_or_else(|e| panic!("{PATH} dbg={dbg}: {e}"));
    assert_eq!(lift.inputs, [32, 32, 32]);
    assert_eq!(lift.out_widths, [32]);
    assert_eq!(lift.panics.len(), 3);
    let mir = lift.checked().expect("check R-MIR");
    let pisa = recant_backend::compile(&mir).expect("compile PISA-T");
    for (args, output) in multiplier_cases() {
        let (start, end) = stores(&lift, &args, output);
        for (from, to, dir, emu_dir) in [
            (&start, &end, Dir::Forward, EmuDir::Forward),
            (&end, &start, Dir::Backward, EmuDir::Backward),
        ] {
            let label = format!("dbg={dbg} {args:?} {dir:?}");
            assert_eq!(
                run(&mir, dir, FUEL, 64, from),
                Ok(to.clone()),
                "R-MIR {label}"
            );
            assert_eq!(
                pisa.run(pisa.load(from, emu_dir), 10_000_000),
                Outcome::Done(to.clone()),
                "PISA-T {label}"
            );
        }
    }
}

#[test]
fn multiplier_matches_native_in_both_directions() {
    for dbg in [0, 2] {
        check(dbg);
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

#[test]
#[ignore = "needs Bend 2 (bun); run with --ignored"]
fn multiplier_runs_on_core_bend() {
    use recant_syntax::corebend::{Exec, exec_all};
    use recant_syntax::runs::Outcome as Core;

    let lift = recant_lift::lift(ir(0), PATH).expect("lift");
    let program = recant_syntax::lower::lower(&lift.program).expect("core terms");
    let (mut execs, mut want) = (Vec::new(), Vec::new());
    for (args, output) in multiplier_cases() {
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

fn requantize_cases() -> impl Iterator<Item = (Vec<u32>, Option<u32>)> {
    use recant_workloads::quant::{Activation, Requant, requantize};

    let relu = Activation::relu;
    let none = Activation::NONE;
    let bounds = Activation { min: -30, max: 50 };
    let bad = Activation { min: 7, max: -5 };
    [
        (0, i32::MIN, 31, -7, none, false),
        (0, i32::MAX, 0, 0, relu(0), false),
        (18, i32::MAX, -1, 11, none, false),
        (-18, i32::MAX, -1, -11, none, false),
        (18, i32::MAX, 1, -11, none, false),
        (-18, i32::MAX, 1, 11, none, false),
        (-32, i32::MAX, 0, -12, relu(-12), false),
        (32, i32::MAX, 0, 12, relu(12), false),
        (-51, i32::MAX, 0, 0, bounds, false),
        (51, i32::MAX, 0, 0, bounds, false),
        (23, i32::MAX, 0, 20, bounds, false),
        (i32::MAX, i32::MAX, 0, 127, none, false),
        (i32::MIN, i32::MAX, 0, -128, none, false),
        (i32::MIN, i32::MIN, 0, 0, none, false),
        (i32::MIN, i32::MAX, -31, -4, none, false),
        (i32::MAX, i32::MAX, -31, 4, none, false),
        (9, i32::MAX, 0, 0, bad, true),
        (1, i32::MAX, -32, 0, none, true),
        (1, i32::MAX, 32, 0, none, true),
        (i32::MAX, i32::MAX, 1, 0, none, true),
    ]
    .into_iter()
    .map(|(x, multiplier, shift, zp, act, stops)| {
        let rust =
            std::panic::catch_unwind(|| requantize(x, Requant { multiplier, shift }, zp, act));
        assert_eq!(rust.is_err(), stops);
        (
            vec![
                x as u32,
                multiplier as u32,
                shift as u32,
                zp as u8 as u32,
                act.min as u8 as u32,
                act.max as u8 as u32,
            ],
            rust.ok().map(|r| r as u8 as u32),
        )
    })
}

#[test]
fn requantize_matches_native_in_both_directions() {
    use crate::quant_ir::REQUANTIZE;
    use recant_mir::interp::Stop;

    for dbg in [0, 2] {
        let lift = recant_lift::lift(ir(dbg), REQUANTIZE)
            .unwrap_or_else(|err| panic!("{REQUANTIZE} dbg={dbg}: {err}"));
        assert_eq!(lift.inputs, [32, 32, 32, 8, 8, 8]);
        assert_eq!(lift.out_widths, [8]);
        assert_eq!(lift.panics.len(), 1);
        assert_eq!(lift.callees.len(), 1);
        assert_eq!(lift.callees[0].lifted.panics.len(), 3);
        let mir = lift.checked().expect("check R-MIR");
        let pisa = recant_backend::compile(&mir).expect("compile PISA-T");
        for (args, output) in requantize_cases() {
            let (start, end) = stores(&lift, &args, output.unwrap_or_default());
            for (from, to, dir, emu_dir) in [
                (&start, &end, Dir::Forward, EmuDir::Forward),
                (&end, &start, Dir::Backward, EmuDir::Backward),
            ] {
                let label = format!("dbg={dbg} {args:?} {dir:?}");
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
}

#[test]
fn requantize_real_ir_near_misses_are_refused() {
    use crate::quant_ir::{REQUANTIZE, requantize_near_misses};
    for dbg in [0, 2] {
        for (label, bad) in requantize_near_misses(dbg) {
            recant_lift::two64::read(&bad, REQUANTIZE).expect_err(label);
            recant_lift::lift(&bad, REQUANTIZE).expect_err(label);
        }
    }
}

#[test]
fn requantize_reads_nsw_truncation_and_smax_range() {
    use crate::quant_ir::{REQUANTIZE, requantize_edit};
    for dbg in [0, 2] {
        let with_nsw = requantize_edit(dbg, "trunc i64 %max.self.i", "trunc nsw i64 %max.self.i");
        recant_lift::lift(&with_nsw, REQUANTIZE).expect("trunc nsw");
        let with_max = ir(dbg).replace("@llvm.smin.i64", "@llvm.smax.i64");
        recant_lift::lift(&with_max, REQUANTIZE).expect("smax with ranges");
    }
}

#[test]
#[ignore = "needs Bend 2 (bun); run with --ignored"]
fn requantize_runs_on_core_bend() {
    use crate::quant_ir::REQUANTIZE;
    use recant_syntax::corebend::{Exec, exec_all};
    use recant_syntax::runs::Outcome as Core;

    for dbg in [0, 2] {
        let lift = recant_lift::lift(ir(dbg), REQUANTIZE).expect("lift requantize");
        let program = recant_syntax::lower::lower(&lift.program).expect("core terms");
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
    use crate::quant_ir::{REQUANTIZE, panic_store_constants};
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
