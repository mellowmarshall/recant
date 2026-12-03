#![doc = "End-to-end checked arithmetic and branch-token execution on PISA-T."]

use recant_backend::{Compiled, compile, exec::Outcome};
use recant_emu::machine::Dir as EmuDir;
use recant_mir::{
    interp::{State, Stop, run, run_before_stop},
    ir::{Dir, Module},
    lower::lower,
    parse::parse,
    print::print,
    wf::check,
};

fn build(source: &str) -> (Module, Compiled) {
    let program = recant_syntax::parse(source).unwrap_or_else(|errors| panic!("{errors:#?}"));
    let module = lower(&program).unwrap();
    assert_eq!(parse(&print(&module)).unwrap(), module);
    let compiled = compile(&check(&module).unwrap()).unwrap();
    (module, compiled)
}

fn done(p: &Compiled, words: &[u32], dir: EmuDir) -> Vec<u32> {
    match p.run(p.load(words, dir), 1_000_000) {
        Outcome::Done(w) => w,
        other => panic!("{other:?}"),
    }
}

fn round_trip(m: &Module, p: &Compiled, start: &[u32], want: &[u32]) {
    let checked = check(m).unwrap();
    assert_eq!(run(&checked, Dir::Forward, 100, 100, start).unwrap(), want);
    assert_eq!(done(p, start, EmuDir::Forward), want);
    assert_eq!(run(&checked, Dir::Backward, 100, 100, want).unwrap(), start);
    assert_eq!(done(p, want, EmuDir::Backward), start);
}

#[test]
fn shifts_use_the_full_count_and_keep_the_sign() {
    let (m, p) = build(
        "x y left right signed\nprocedure main
      left ^= x << (y + 0); right += x >> y; signed -= x >>$ y",
    );
    for x in [0, 1, 0x8123_4567, 0x7123_4567, u32::MAX] {
        for y in [0, 1, 2, 7, 17, 30, 31, 32, 33, 64, u32::MAX] {
            let init = [x, y, 0x0102_0304, u32::MAX, 17];
            let expected = [
                x,
                y,
                init[2] ^ x.checked_shl(y).unwrap_or(0),
                init[3].wrapping_add(x.checked_shr(y).unwrap_or(0)),
                init[4].wrapping_sub(((x as i32) >> y.min(31)) as u32),
            ];
            round_trip(&m, &p, &init, &expected);
        }
    }
}

#[test]
fn division_round_trips_signed_and_unsigned_corners() {
    let (m, p) = build(
        "a b q r signedq signedr\nprocedure main
       q ^= a / b; r ^= a % b; signedq ^= a /$ b; signedr ^= a %$ b",
    );
    for a in [0, 1, 7, 0x8000_0000, 0x7fff_ffff, (-7i32) as u32, u32::MAX] {
        for b in [1, 2, 3, 0x8000_0000, 0x7fff_ffff, (-3i32) as u32, u32::MAX] {
            if let (Some(q), Some(r)) = (
                (a as i32).checked_div(b as i32),
                (a as i32).checked_rem(b as i32),
            ) {
                round_trip(
                    &m,
                    &p,
                    &[a, b, 97, 0, 0, 0],
                    &[a, b, 97 ^ (a / b), a % b, q as u32, r as u32],
                );
            }
        }
    }
}

#[test]
fn arithmetic_assertion_leaves_the_store_unchanged() {
    for op in ["/", "%", "/$", "%$"] {
        let (m, p) = build(&format!("a b out\nprocedure main\n out += 9 + (a {op} b)"));
        let checked = check(&m).unwrap();
        for start in [[7, 0, 113], [0x8000_0000, u32::MAX, 113]] {
            if start[1] != 0 && !op.ends_with('$') {
                continue;
            }
            for (dir, emu) in [
                (Dir::Forward, EmuDir::Forward),
                (Dir::Backward, EmuDir::Backward),
            ] {
                let s = State::flat(m.vars.len(), &start).unwrap();
                let (why, _) = run_before_stop(&checked, dir, 100, 100, s).unwrap_err();
                assert_eq!(why, Stop::Assert, "{op} {dir:?}");
                let Outcome::Assert(at) = p.run(p.load(&start, emu), 100_000) else {
                    panic!("{op} {dir:?} {start:?}");
                };
                assert_eq!(p.store(&at), start, "{op} {dir:?}");
            }
        }
    }
}

#[test]
fn branch_bits_survive_distinct_loop_iterations_and_clear_both_ways() {
    let (m, p) = build(
        "x y out\nprocedure main
       with
         for i = 3 to 36 do
           if x & 1 then
             x += 1;
             if y then y -= 1 else y += 1 fi
           else x -= 1 fi
         rof
       do out ^= x + y end",
    );
    assert_eq!(
        m.vars.iter().filter(|v| v.starts_with("$branch")).count(),
        3
    );
    for (x, y) in [(0u32, 0u32), (2, 7), (7, 13), (u32::MAX, 0)] {
        let mut setup_x = x;
        let mut setup_y = y;
        for _ in 3..=36 {
            if setup_x & 1 != 0 {
                setup_x = setup_x.wrapping_add(1);
                setup_y = if setup_y == 0 { 1 } else { setup_y - 1 };
            } else {
                setup_x = setup_x.wrapping_sub(1);
            }
        }
        round_trip(
            &m,
            &p,
            &[x, y, 99, 0, 0, 0, 0],
            &[x, y, 99 ^ setup_x.wrapping_add(setup_y), 0, 0, 0, 0],
        );
    }
}

#[test]
fn arithmetic_stop_preserves_spilled_store_homes() {
    let names = (0..36)
        .map(|i| format!("v{i}"))
        .collect::<Vec<_>>()
        .join(" ");
    let source = format!("{names}\nprocedure main\n v35 ^= (v33 / v34) << 32");
    let (module, compiled) = build(&source);
    let start = (1..=36)
        .map(|v| if v == 35 { 0 } else { v })
        .collect::<Vec<u32>>();
    assert!(compiled.layout.is_spilled());
    for dir in [EmuDir::Forward, EmuDir::Backward] {
        let outcome = compiled.run(compiled.load(&start, dir), 100_000);
        let Outcome::Assert(at) = outcome else {
            panic!("{outcome:?}");
        };
        assert_eq!(compiled.store(&at), start, "{dir:?}");
    }
    assert_eq!(module.vars.len(), start.len());
}

#[test]
fn arithmetic_guards_in_control_flow_and_calls_stop_in_both_directions() {
    for source in [
        "a b out\nprocedure main\n if a / b then out ^= 1 fi a / b",
        "a b out\nprocedure main\n from a % b do out ^= 1 until a % b",
        "a b out\nprocedure divide\n out += a / b\nprocedure main\n call divide; uncall divide",
    ] {
        let (m, p) = build(source);
        let checked = check(&m).unwrap();
        for (dir, emu) in [
            (Dir::Forward, EmuDir::Forward),
            (Dir::Backward, EmuDir::Backward),
        ] {
            assert_eq!(run(&checked, dir, 100, 100, &[7, 0, 5]), Err(Stop::Assert));
            let result = p.run(p.load(&[7, 0, 5], emu), 100_000);
            let Outcome::Assert(at) = result else {
                panic!("{source}: {result:?}")
            };
            assert_eq!(p.store(&at), [7, 0, 5]);
        }
    }
}

#[test]
fn a_nested_with_body_can_use_its_enclosing_setup_token() {
    let (m, p) = build(
        "a b out\nprocedure main
      with with b ^= 1 do if a then a -= 1 fi end do out ^= a end",
    );
    assert_eq!(m.branch_token_words(), 1);
    round_trip(&m, &p, &[11, 9, 0, 0], &[11, 9, 10, 0]);
}
