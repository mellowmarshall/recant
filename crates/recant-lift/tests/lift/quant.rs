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
