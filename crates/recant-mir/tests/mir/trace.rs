use recant_mir::{
    interp::{Cell, State, Stop, run, run_bounded, run_state, run_traced, run_traced_bounded},
    ir::{Dir, Module},
    lower::lower,
    wf,
};

fn module(src: &str) -> Module {
    lower(&recant_syntax::parse(src).expect("parse")).expect("lower")
}

#[test]
fn real_example_vectors_match_untraced_in_both_directions() {
    for ex in crate::support::all_examples() {
        let p = recant_syntax::parse_file(&ex.path, &ex.src).expect("parse example");
        let m = lower(&p).expect("lower");
        let c = wf::check(&m).expect("checked");
        for vector in ex.runs {
            for dir in [Dir::Forward, Dir::Backward] {
                let start = State::flat(m.vars.len(), &vector.start).expect("store");
                let report = run_traced(&c, dir, vector.fuel, vector.budget, start.clone(), 3);
                assert_eq!(
                    report.result.as_ref().map(State::words).map_err(|e| *e),
                    run(&c, dir, vector.fuel, vector.budget, &vector.start),
                    "{} {dir:?}",
                    ex.file
                );
                assert!(report.events.len() <= 3);
                assert_eq!(report.truncated, report.steps > 3);
                let bounded = run_traced_bounded(&c, dir, 12, start.clone(), 2);
                assert_eq!(
                    bounded.result,
                    run_bounded(&c, dir, 12, start, |_| {}),
                    "{} bounded {dir:?}",
                    ex.file
                );
            }
        }
    }
}

#[test]
fn reverse_deltas_memory_flags_and_original_instruction_indices() {
    let m = module("x a\nprocedure main\n x += 2; x <=> m[a]; park x; wake x\n");
    let c = wf::check(&m).unwrap();
    let start = State::flat(2, &[3, 0, 9]).unwrap();
    let forward = run_traced(&c, Dir::Forward, 8, 8, start.clone(), 100);
    let end = forward.result.clone().unwrap();
    assert_eq!(
        run_state(&c, Dir::Forward, 8, 8, start.clone()),
        Ok(end.clone())
    );
    let back = run_traced(&c, Dir::Backward, 8, 8, end, 100);
    assert_eq!(back.result, Ok(start));
    let f: Vec<_> = forward
        .events
        .iter()
        .filter(|e| !e.deltas.is_empty())
        .collect();
    let b: Vec<_> = back
        .events
        .iter()
        .filter(|e| !e.deltas.is_empty())
        .rev()
        .collect();
    assert_eq!(f.len(), b.len());
    for (f, b) in f.iter().zip(b) {
        assert_eq!(f.site, b.site);
        for (fd, bd) in f.deltas.iter().zip(&b.deltas) {
            assert_eq!(
                (&fd.target, fd.before, fd.after),
                (&bd.target, bd.after, bd.before)
            );
        }
    }
    assert!(
        f.iter()
            .any(|e| e.deltas.iter().any(|d| d.target == "m[0]"))
    );
    assert!(
        f.iter()
            .any(|e| e.deltas.iter().any(|d| d.target == "park(x)"))
    );
    for limit in [0, 1, 4, 5] {
        let r = run_traced(
            &c,
            Dir::Forward,
            8,
            8,
            State::flat(2, &[3, 0, 9]).unwrap(),
            limit,
        );
        assert_eq!(r.events.len(), limit);
        assert_eq!(r.steps, 5);
        assert_eq!(r.truncated, limit < 5);
        assert_eq!(r.result, forward.result);
    }
}

#[test]
fn every_stop_keeps_live_store_and_nested_backtrace() {
    for (body, start, dir, fuel, stop) in [
        (
            "x += 7; if x then skip else skip fi 0",
            Cell::live(0),
            Dir::Forward,
            8,
            Stop::Assert,
        ),
        (
            "x += 7; x <=> m[1]",
            Cell::live(0),
            Dir::Forward,
            8,
            Stop::Mem,
        ),
        (
            "burn x; x -= 7",
            Cell::live(0),
            Dir::Backward,
            8,
            Stop::Horizon,
        ),
        (
            "x += 7",
            Cell {
                w: 4,
                park: Some(false),
            },
            Dir::Forward,
            8,
            Stop::Parked,
        ),
        ("parkz x", Cell::live(4), Dir::Forward, 8, Stop::Null),
        ("call q", Cell::live(4), Dir::Forward, 3, Stop::Fuel),
    ] {
        let m = module(&format!(
            "x\nprocedure q\n {body}\nprocedure p\n call q\nprocedure main\n call p\n"
        ));
        let c = wf::check(&m).unwrap();
        let start = State {
            vars: vec![start],
            mem: vec![12],
        };
        let r = run_traced(&c, dir, fuel, 8, start.clone(), 1);
        assert_eq!(r.result, Err(stop));
        assert_eq!(r.result, run_state(&c, dir, fuel, 8, start));
        assert_eq!(
            r.backtrace
                .iter()
                .map(|f| f.proc.as_str())
                .collect::<Vec<_>>(),
            ["main", "p", "q"]
        );
        assert_eq!(
            r.backtrace.iter().map(|f| f.depth).collect::<Vec<_>>(),
            [0, 1, 2]
        );
        assert!(r.backtrace.iter().all(|f| f.dir == dir));
        assert_eq!(
            r.store_at_stop.unwrap().words(),
            vec![
                if matches!(stop, Stop::Assert | Stop::Mem | Stop::Horizon) {
                    7
                } else {
                    4
                },
                12
            ]
        );
    }
    let m = module("x\nprocedure main\n x += 1\n");
    let c = wf::check(&m).unwrap();
    for (state, fuel, stop) in [
        (State::default(), 8, Stop::Check),
        (State::flat(1, &[5]).unwrap(), 0, Stop::Fuel),
    ] {
        let r = run_traced(&c, Dir::Forward, fuel, 8, state.clone(), 3);
        assert_eq!(r.result, Err(stop));
        assert_eq!(r.steps, 0);
        assert_eq!(r.store_at_stop, Some(state));
        assert_eq!(r.backtrace.len(), 1);
    }
}
