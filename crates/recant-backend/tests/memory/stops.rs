//! The stop-by-stop table (crate README, Stops): each core stop of the
//! memory and park statements against the PISA-T trap the compiled
//! program stops with, forward and backward; double-fault (b); and the
//! parked variables that code would not name.

use super::{Built, build, module};
use recant_emu::machine::Trap;
use recant_mir::interp::{State, Stop};
use recant_mir::ir::Dir;
use std::collections::BTreeMap;

/// One row of the table: a program, its memory size, a start store, a
/// direction, and the core stop R-MIR gives there.
struct Row {
    src: &'static str,
    msize: u32,
    start: &'static [u32],
    dir: Dir,
    stop: Stop,
}

const fn row(src: &'static str, msize: u32, start: &'static [u32], dir: Dir, stop: Stop) -> Row {
    Row {
        src,
        msize,
        start,
        dir,
        stop,
    }
}

const EXCH_A: &str = "x a\nprocedure main\n  x <=> m[a]";
const MXOR_A: &str = "x a\nprocedure main\n  x ^= m[a + 1]";
const PARKED_EXCH: &str = "x a\nprocedure main\n  park x;\n  x <=> m[a];\n  wake x";
const PARKZ: &str = "a b\nprocedure main\n  parkz b;\n  a += 1;\n  wakez b";
const CROSS: &str = "a b\nprocedure main\n  parkz b;\n  a += 1;\n  wake b";
const BURN: &str = "a b\nprocedure main\n  b += a;\n  burn a";

/// Each core stop, forward and backward.
const ROWS: &[Row] = &[
    row(EXCH_A, 2, &[5, 2, 7, 8], Dir::Forward, Stop::Mem),
    row(EXCH_A, 2, &[5, 2, 7, 8], Dir::Backward, Stop::Mem),
    row(MXOR_A, 2, &[5, 0xFFFF_FFFE, 7, 8], Dir::Forward, Stop::Mem),
    row(MXOR_A, 2, &[5, 1, 7, 8], Dir::Backward, Stop::Mem),
    row(PARKED_EXCH, 2, &[5, 1, 7, 8], Dir::Forward, Stop::Parked),
    row(PARKED_EXCH, 2, &[5, 9, 7, 8], Dir::Forward, Stop::Parked),
    row(PARKED_EXCH, 2, &[5, 9, 7, 8], Dir::Backward, Stop::Parked),
    row(PARKZ, 0, &[1, 7], Dir::Forward, Stop::Null),
    row(PARKZ, 0, &[1, 7], Dir::Backward, Stop::Null),
    row(CROSS, 0, &[1, 0], Dir::Forward, Stop::Parked),
    row(CROSS, 0, &[1, 0], Dir::Backward, Stop::Parked),
    row(BURN, 0, &[3, 0], Dir::Backward, Stop::Horizon),
];

/// Every row stops on the emulator with a trap that `Compiled::core_stop` maps to
/// R-MIR's stop, and its run retraces; the table, printed, has each of
/// the four memory and park stops in both directions.
#[test]
fn each_core_stop_is_its_pisa_t_trap_both_ways() {
    let mut table: BTreeMap<(&str, &str), Trap> = BTreeMap::new();
    for (k, r) in ROWS.iter().enumerate() {
        let m = module(&format!("row {k}"), r.src);
        let b = build(&format!("row {k}"), &m, r.msize);
        let s = State::flat(m.vars.len(), r.start).expect("a store");
        assert_eq!(b.agrees(&s, r.dir), Err(r.stop), "row {k}");
        let (got, trap) = b.emulate(&s, r.dir, None);
        assert_eq!(got, super::Got::Stop(r.stop), "row {k}");
        let dir = ["forward", "backward"][r.dir as usize];
        table.insert((r.stop.name(), dir), trap);
    }
    for ((stop, dir), trap) in &table {
        println!("{stop:9} {dir:8} {trap:?}");
    }
    for stop in [Stop::Mem, Stop::Parked, Stop::Null, Stop::Horizon] {
        for dir in ["forward", "backward"] {
            if (stop, dir) != (Stop::Horizon, "forward") {
                assert!(table.contains_key(&(stop.name(), dir)), "{stop} {dir}");
            }
        }
    }
}

/// The same table on core.bend's `exec` (Bend 2, #449): each row's
/// program, lowered by recant-syntax to core terms, run from the row's
/// start (its words, then its data memory) in the row's direction (the
/// backward run is `inv(prog)`), stops with the row's core stop. So each
/// stop of park, parkz, wake, wakez, burn and the memory statements is
/// the same on the three machines, both ways. Light: one Bend file of 12
/// runs, under 1 s. Run it with `cargo test -p recant-backend --test
/// memory -- --ignored core_bend`.
#[cfg(feature = "opt-in")]
#[test]
#[ignore = "needs Bend 2 (bun); run with --ignored"]
fn each_core_stop_is_core_bends_stop_both_ways() {
    use recant_ast::corebend::Exec;
    use recant_ast::corebend::exec_all;
    use recant_ast::runs::Outcome;
    let mut execs = Vec::new();
    for r in ROWS {
        let p = recant_syntax::parse(r.src).unwrap_or_else(|d| panic!("{d:?}"));
        let t = recant_ast::lower::lower(&p).unwrap_or_else(|d| panic!("{d:?}"));
        assert_eq!(r.start.len(), t.vars + r.msize as usize);
        execs.push(Exec {
            procs: t.procs,
            prog: t.prog,
            inverse: matches!(r.dir, Dir::Backward),
            and_back: false,
            fuel: super::GENEROUS,
            budget: super::GENEROUS,
            start: r.start.to_vec(),
            vars: t.vars,
        });
    }
    let core = include_str!("../../../../spec/core/core.bend");
    let got = exec_all(core, &execs, "recant-backend-stops").unwrap_or_else(|e| panic!("{e}"));
    let want: Vec<Vec<Outcome>> = ROWS
        .iter()
        .map(|r| vec![Outcome::Stop(r.stop.name().to_string())])
        .collect();
    assert_eq!(got, want);
}

/// Double-fault (b): a backward step onto a burn whose variable is parked.
/// The core's inverse of `burn` does not read the park flag and stops with
/// `SHorizon`; PISA-T's backward `BURN a` checks the flag first (`TPark`).
/// The backend's `BURN w` after `BURN a` (w a zero temporary, never
/// parked) is the first horizon a backward run meets, so it stops with
/// `THorizon` there, as the core does.
#[test]
fn a_backward_step_onto_a_parked_burn_stops_at_the_horizon() {
    let src = "a b\nprocedure main\n  burn a;\n  wake a";
    let m = module("double fault", src);
    let b = build("double fault", &m, 0);
    let s = State::flat(2, &[3, 4]).expect("a store");
    // forward, the wake of a live a stops; backward, `park a` then the
    // inverse of the burn
    assert_eq!(b.agrees(&s, Dir::Forward), Err(Stop::Parked));
    assert_eq!(b.agrees(&s, Dir::Backward), Err(Stop::Horizon));
    let (_, trap) = b.emulate(&s, Dir::Backward, None);
    assert_eq!(trap, Trap::THorizon);
    assert!(b.p.asm.contains("BURN r1\n    BURN r4\n"), "{}", b.p.asm);
}

/// In a module that parks, code that does not name a register of a
/// variable it reads or writes on every path (`x += 0`, a shift by 32 or
/// more, in an update, an address or a condition; a rotation by a
/// variable amount whose clear bits skip the `ROTL`) still stops with
/// `TPark` when the variable is parked: it starts with `XORI v, 0` for it
/// (crate::select, Parked variables).
#[test]
fn a_parked_variable_that_code_would_not_name_still_stops() {
    let (f, b) = (Dir::Forward, Dir::Backward);
    let cases: [(&str, u32, &[u32], Dir); 8] = [
        ("x y\nprocedure main\n  park x;\n  x += 0", 1, &[0, 0, 5], f),
        (
            "x y\nprocedure main\n  park y;\n  x ^= y << 32",
            1,
            &[0, 0, 5],
            f,
        ),
        (
            "x y\nprocedure main\n  park y;\n  x <=> m[y >> 40]",
            1,
            &[0, 0, 5],
            f,
        ),
        (
            "x y\nprocedure main\n  park y;\n  if y << 33 == 0 then x += 1 else skip fi x == 1",
            1,
            &[0, 0, 5],
            f,
        ),
        (
            "x y\nprocedure main\n  park x;\n  x rotl= y;\n  wake x",
            0,
            &[5, 0],
            f,
        ),
        (
            "x y\nprocedure main\n  park x;\n  x rotl= y;\n  wake x",
            0,
            &[5, 32],
            f,
        ),
        (
            "x y\nprocedure main\n  park x;\n  x rotr= y;\n  wake x",
            0,
            &[5, 0],
            b,
        ),
        (
            "x y\nprocedure main\n  park x;\n  x rotl= y & 32;\n  wake x",
            0,
            &[5, 32],
            f,
        ),
    ];
    for (k, (src, msize, start, dir)) in cases.into_iter().enumerate() {
        let m = module(&format!("case {k}"), src);
        let b: Built = build(&format!("case {k}"), &m, msize);
        let s = State::flat(2, start).expect("a store");
        assert_eq!(b.agrees(&s, dir), Err(Stop::Parked), "case {k}");
        assert!(b.p.asm.contains(", 0\n"), "case {k}: {}", b.p.asm);
    }
}

/// In a memory-only module (`msize > 0`, no `park`/`wake` statements, so
/// `layout.stops()` holds while `layout.parks()` is false), `recant-smt`'s
/// simulation certificate still quantifies over free park flags on every
/// resident variable. A multi-term update (`d += a + (b + c)`) must therefore
/// emit `XORI v, 0` stop checks before mutating `d` so a pre-parked operand
/// traps with `TPark` before `d` changes, forward and backward.
#[test]
fn memory_only_multi_term_update_stops_before_effect_on_parked_operand() {
    let src = "a b c d\nprocedure main\n  d += a + (b + c);\n  a <=> m[0]";
    let m = module("mem_only_multi_term", src);
    let b: Built = build("mem_only_multi_term", &m, 1);
    assert!(b.p.uses_memory());
    assert!(!b.p.layout.parks());
    assert!(b.p.asm.contains("XORI "), "{}", b.p.asm);

    let mut s = State::flat(4, &[7, 11, 13, 19, 0]).expect("a store");
    s.vars[1].park = Some(false); // `b` parked at entry (free park flag)
    assert_eq!(b.agrees(&s, Dir::Forward), Err(Stop::Parked));

    // Backward enters through `a <=> m[0]` (which does not touch `b`) and then
    // hits `d += a + (b + c)` in reverse: `b` must trap before `d` is mutated.
    assert_eq!(b.agrees(&s, Dir::Backward), Err(Stop::Parked));

    // Explicitly verify the target `d` itself was not mutated before `TPark`
    // (`effect::kept` skips `before.writes`, which includes `d`).
    let recant_backend::regs::Home::Reg(d_reg) = b.p.layout.home(3) else {
        panic!("d must live in a register");
    };
    for dir in [
        recant_emu::machine::Dir::Forward,
        recant_emu::machine::Dir::Backward,
    ] {
        let res = recant_emu::step::run(
            super::LIMIT,
            recant_emu::machine::Res::Run(b.machine(&s, dir)),
        );
        let recant_emu::machine::Res::Stop(trap, at) = res else {
            panic!("expected TPark stop in {dir:?}");
        };
        assert_eq!(trap, Trap::TPark, "{dir:?}");
        assert_eq!(
            at.reg(d_reg),
            19,
            "{dir:?}: target d mutated before TPark on parked operand b:\n{}",
            b.p.asm
        );
    }
}
