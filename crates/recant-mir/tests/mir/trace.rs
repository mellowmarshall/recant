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
        assert_eq!(r.frames, vec![r.backtrace]);
    }
}

#[test]
fn debugger_frames_cover_each_cursor_and_preserve_call_sites() {
    let m = module(
        "x\nprocedure leaf\n x += 3\nprocedure outer\n call leaf\nprocedure main\n call outer; uncall outer; x += 9\n",
    );
    let c = wf::check(&m).unwrap();
    let start = State::flat(1, &[0]).unwrap();
    let r = run_traced(&c, Dir::Forward, 8, 8, start.clone(), 100);
    assert_eq!(r.initial_state, start);
    assert_eq!(r.frames.len(), r.events.len() + 1);
    assert_eq!(
        r.frames.iter().map(Vec::len).collect::<Vec<_>>(),
        [1, 2, 3, 3, 2, 1, 2, 3, 3, 2, 1, 1, 0]
    );
    for (i, event) in r.events.iter().enumerate() {
        let frame = r.frames[i].last().unwrap();
        assert_eq!(
            (&frame.proc, frame.dir, frame.depth, frame.site),
            (&event.proc, event.dir, event.depth, event.site)
        );
        for parent in &r.frames[i][..r.frames[i].len() - 1] {
            let call = r.events[..i]
                .iter()
                .rev()
                .find(|e| e.depth == parent.depth)
                .unwrap();
            assert_eq!(parent.site, call.site);
        }
    }
    assert_eq!(
        r.frames[7].iter().map(|f| f.dir).collect::<Vec<_>>(),
        [Dir::Forward, Dir::Backward, Dir::Backward]
    );
    for limit in 0..=r.events.len() {
        let prefix = run_traced(&c, Dir::Forward, 8, 8, start.clone(), limit);
        assert_eq!(prefix.frames, r.frames[..=limit]);
        assert_eq!(prefix.result, r.result);
    }
}

#[test]
fn debugger_deltas_restore_exact_state_across_calls_flags_memory_and_stops() {
    for tail in ["skip", "if x then skip else skip fi 0"] {
        let m = module(&format!(
            "x a z\nprocedure leaf\n x += 2; x <=> m[a]; park x; parkz z; wakez z; wake x; {tail}\nprocedure outer\n call leaf\nprocedure main\n call outer; uncall outer\n"
        ));
        let c = wf::check(&m).unwrap();
        let start = State::flat(3, &[3, 0, 0, 9, 8]).unwrap();
        for dir in [Dir::Forward, Dir::Backward] {
            let r = run_traced(&c, dir, 8, 8, start.clone(), 100);
            let mut state = r.initial_state.clone();
            let apply = |state: &mut State, d: &recant_mir::interp::TraceDelta, value| {
                if let Some(a) = d
                    .target
                    .strip_prefix("m[")
                    .and_then(|s| s.strip_suffix(']'))
                {
                    state.mem[a.parse::<usize>().unwrap()] = value;
                } else if let Some(n) = d
                    .target
                    .strip_prefix("park(")
                    .and_then(|s| s.strip_suffix(')'))
                {
                    state.vars[m.vars.iter().position(|v| v == n).unwrap()].park = match value {
                        0 => None,
                        1 => Some(false),
                        2 => Some(true),
                        _ => panic!("bad park"),
                    };
                } else {
                    state.vars[m.vars.iter().position(|v| v == &d.target).unwrap()].w = value;
                }
            };
            for e in &r.events {
                for d in &e.deltas {
                    apply(&mut state, d, d.after);
                }
            }
            assert_eq!(
                &state,
                r.result.as_ref().ok().or(r.store_at_stop.as_ref()).unwrap()
            );
            if r.result.is_err() {
                assert_eq!(r.frames.last().unwrap(), &r.backtrace);
                assert_eq!(
                    r.frames.last().unwrap().last().unwrap().site,
                    r.stop_site.unwrap()
                );
            }
            for e in r.events.iter().rev() {
                for d in e.deltas.iter().rev() {
                    apply(&mut state, d, d.before);
                }
            }
            assert_eq!(state, start);
        }
    }
}
