//! A statement that stops does so before any effect (#347): the code of
//! a statement with more than one instance names each variable it reads
//! before its first write of another variable (a forward run meets that
//! one first) and after its last (a backward run meets that one first),
//! with `XORI v, 0` where its own instructions do not (crate README, Park
//! and burn). Each case stops with the machine in the core's state before
//! the statement (`super::effect::kept`, the target included), and its
//! code is pinned.

use super::{Built, build, module};
use recant_mir::interp::{State, Stop};
use recant_mir::ir::Dir;

/// `b`'s code holds `lines` in order, one after the other (checked after
/// its runs, so that a run's failure shows first).
fn pinned(b: &Built<'_>, lines: &[&str]) {
    let want: String = lines.iter().map(|l| format!("    {l}\n")).collect();
    assert!(
        b.p.asm.contains(&want),
        "{}: want\n{want}in\n{}",
        b.name,
        b.p.asm
    );
}

/// The store `words` of three variables (then the memory), with the
/// variables `parked` parked (at the peak).
fn store(words: &[u32], parked: &[usize]) -> State {
    let mut s = State::flat(3, words).expect("a store");
    for i in parked {
        s.vars[*i].park = Some(false);
    }
    s
}

/// `src` compiled with `msize` stops with `stop` from each start (its
/// words and parked variables) in its direction, and its code holds
/// `lines` (one after the other).
fn stops(src: &str, msize: u32, runs: &[(&[u32], &[usize], Dir, Stop)], lines: &[&str]) {
    let m = module(src, src);
    let b = build(src, &m, msize);
    for (words, parked, dir, stop) in runs {
        let s = store(words, parked);
        assert_eq!(
            b.agrees(&s, *dir),
            Err(*stop),
            "{src} {dir:?} from {words:?}"
        );
    }
    pinned(&b, lines);
}

const THREE: &[u32] = &[3, 4, 5];

/// `park c; a += b + c`: the park check of `c` before `ADD a, b`.
#[test]
fn park_then_a_two_instance_update() {
    stops(
        "a b c\nprocedure main\n  park c;\n  a += b + c",
        0,
        &[(THREE, &[], Dir::Forward, Stop::Parked)],
        &["XORI r3, 0", "ADD r1, r2", "ADD r1, r3"],
    );
}

/// `a += b + c; wake c` with `c` parked stops forward; backward from `b`
/// live, the inverse of `wake b` parks `b` and the run meets `ADD a, c`
/// first, so `b`'s check goes last.
#[test]
fn wake_after_a_two_instance_update_both_ways() {
    stops(
        "a b c\nprocedure main\n  a += b + c;\n  wake c",
        0,
        &[(THREE, &[2], Dir::Forward, Stop::Parked)],
        &["XORI r3, 0", "ADD r1, r2", "ADD r1, r3"],
    );
    stops(
        "a b c\nprocedure main\n  a += b + c;\n  wake b",
        0,
        &[(THREE, &[], Dir::Backward, Stop::Parked)],
        &["ADD r1, r2", "ADD r1, r3", "XORI r2, 0"],
    );
}

/// `burn a` before `a += b + c` with `c` parked: the burn happened (`a` is
/// 0 at the stop) and the update did not.
#[test]
fn burn_then_a_two_instance_update_of_the_burnt_variable() {
    stops(
        "a b c\nprocedure main\n  burn a;\n  a += b + c;\n  wake c",
        0,
        &[(THREE, &[2], Dir::Forward, Stop::Parked)],
        &["XORI r3, 0", "ADD r1, r2", "ADD r1, r3"],
    );
}

/// `a ^= b ^ c` and `a -= b * c` (`NEG a` before the `MAC`), with `c`
/// parked forward and, backward, `b` parked by the inverse of `wake b`.
#[test]
fn an_exclusive_or_and_a_product_both_ways() {
    let cases: [(&str, &[&str]); 2] = [
        (
            "a ^= b ^ c",
            &["XORI r3, 0", "XOR r1, r2", "XOR r1, r3", "XORI r2, 0"],
        ),
        (
            "a -= b * c",
            &[
                "XORI r2, 0",
                "XORI r3, 0",
                "NEG r1",
                "MAC r1, r2, r3",
                "NEG r1",
                "XORI r2, 0",
                "XORI r3, 0",
            ],
        ),
    ];
    for (stmt, lines) in cases {
        let backward = (THREE, &[][..], Dir::Backward, Stop::Parked);
        let src = format!("a b c\nprocedure main\n  {stmt};\n  wake b");
        stops(&src, 0, &[backward], lines);
        let forward = (THREE, &[2][..], Dir::Forward, Stop::Parked);
        let src = format!("a b c\nprocedure main\n  {stmt};\n  wake c");
        stops(&src, 0, &[forward], lines);
    }
}

/// A guarded `MXOR` and `EXCH` (rules `mxor-guarded`, `exch-guarded`)
/// after the address's own instances: `b >> 40` names no register, so
/// its check goes first and last. With `b` parked the run stops before
/// the access (`SParked`, the address in bounds or not), and with nothing
/// parked and the address past `msize` the guard stops it (`SMem`); each
/// both ways (backward, the inverse of `wake b` parks `b`). Either way
/// `x` and the memory are the core's.
#[test]
fn a_guarded_access_after_the_address_instances() {
    for op in ["^=", "<=>"] {
        let src = format!("x a b\nprocedure main\n  x {op} m[a + (b >> 40)];\n  wake b");
        let (inb, past): (&[u32], &[u32]) = (&[5, 1, 9, 11, 13], &[5, 7, 9, 11, 13]);
        let runs = [
            (inb, &[2][..], Dir::Forward, Stop::Parked),
            (past, &[2][..], Dir::Forward, Stop::Parked),
            (past, &[][..], Dir::Forward, Stop::Mem),
            (inb, &[][..], Dir::Backward, Stop::Parked),
            (past, &[][..], Dir::Backward, Stop::Parked),
        ];
        stops(&src, 2, &runs, &["XORI r3, 0"]);
        let m = module(op, &src);
        let b = build(op, &m, 2);
        let checks = b.p.asm.matches("    XORI r3, 0\n").count();
        assert_eq!(checks, 2, "{op}: first and last\n{}", b.p.asm);
    }
}

/// `stmt; then` in a 30-variable module: v0 to v20 pinned in registers r1
/// to r21 (via a never-taken branch after `then`), v21 to v29 in the frame
/// (`v29` in word 9).
fn spilled(stmt: &str, then: &str) -> String {
    let names: Vec<String> = (0..30).map(|i| format!("v{i}")).collect();
    let pin = "if 1 == 2 then from 1 == 1 do v0 += v1; v2 += v3; v4 += v5; v6 += v7; v8 += v9; v10 += v11; v12 += v13; v14 += v15; v16 += v17; v18 += v19; v20 += 1 loop skip until 1 == 1 else skip fi 1 == 2";
    format!(
        "{}\nprocedure main\n  {stmt};\n  {then};\n  {pin}",
        names.join(" ")
    )
}

/// The 30 words 100, 101, ... with the variables `parked` parked.
fn thirty(parked: &[usize]) -> State {
    let words: Vec<u32> = (0..30).map(|i| 100 + i).collect();
    let mut s = State::flat(30, &words).expect("a store");
    for i in parked {
        s.vars[*i].park = Some(false);
    }
    s
}

/// A variable in the frame is never parked, so it gets no check (each
/// would cost its spill moves too): only `v2`, in a register, does. The
/// program sizes are pinned (main's are 10 and 14), and each stops where
/// `v2`'s check is needed: backward for the sum (`ADD v1, v29` comes
/// last), forward for the exclusive or (`XOR v1, v2` comes last).
#[test]
fn a_frame_variable_gets_no_check() {
    let cases = [
        (
            "v1 += v2 + v29",
            7,
            Dir::Backward,
            "XORI r3, 0\n    XORI r29, 9\n",
        ),
        (
            "v1 ^= v28 ^ v29 ^ v2",
            11,
            Dir::Forward,
            "s0:\n    XORI r3, 0\n",
        ),
    ];
    for (stmt, stmt_lines, dir, check) in cases {
        let src = spilled(stmt, "wake v2");
        let m = module(stmt, &src);
        let b = build(stmt, &m, 0);
        let parked: &[usize] = if dir == Dir::Forward { &[2] } else { &[] };
        assert_eq!(b.agrees(&thirty(parked), dir), Err(Stop::Parked), "{stmt}");
        let start = b.p.asm.find("main_b0_s0:\n").expect("s0");
        let end = b.p.asm.find("main_b0_s1:\n").expect("s1");
        let s0 = &b.p.asm[start..end];
        let count = s0.lines().skip(1).count();
        assert_eq!(count, stmt_lines, "{stmt}\n{s0}");
        assert!(s0.contains(check), "{stmt}\n{s0}");
        assert_eq!(s0.matches(", 0\n").count(), 1, "{stmt}\n{s0}");
    }
}

/// A target in the frame (`v29 += v1 + v2`): its code swaps `v29` into a
/// pool register, so at the stop its frame word is 0 and the pool register
/// must hold its word (`super::effect::kept`). `v2` parked forward and
/// `v1` parked backward (by the inverse of `wake v1`) each stop before
/// the first `ADD`.
#[test]
fn a_frame_target_stops_before_its_update() {
    let src = spilled("v29 += v1 + v2", "wake v2");
    let m = module("frame target", &src);
    let b = build("frame target", &m, 0);
    assert_eq!(b.agrees(&thirty(&[2]), Dir::Forward), Err(Stop::Parked));
    let src = spilled("v29 += v1 + v2", "wake v1");
    let m = module("frame target", &src);
    let b = build("frame target", &m, 0);
    assert_eq!(b.agrees(&thirty(&[]), Dir::Backward), Err(Stop::Parked));
    pinned(
        &b,
        &[
            "XORI r3, 0",
            "XORI r29, 9",
            "EXCH r23, [r29]",
            "ADD r23, r2",
            "ADD r23, r3",
        ],
    );
}
