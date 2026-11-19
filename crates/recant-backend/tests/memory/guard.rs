//! The bounds guard at its edges, the guard left out only for a literal
//! address below `msize`, the frame and stack above `msize`, and what the
//! backend still refuses.

use super::{build, module};
use recant_backend::regs::{Home, MAX_BASE};
use recant_backend::{Error, compile_mem};
use recant_mir::interp::{State, Stop};
use recant_mir::ir::Dir;
use recant_mir::wf;

/// `x <=> m[a]` and `x ^= m[a]` with `msize` 4, at every address near the
/// edges: below 4 the access, at 4 and above (up to 2^32 − 1, where a
/// branch-free guard on `!a` would wrap into memory) `SMem`, both ways.
#[test]
fn the_guard_stops_exactly_at_msize_and_above_both_ways() {
    let edges = [
        0,
        3,
        4,
        5,
        0x7FFF_FFFF,
        0x8000_0000,
        0xFFFF_FFFB,
        0xFFFF_FFFC,
        0xFFFF_FFFF,
    ];
    for src in [
        "x a\nprocedure main\n  x <=> m[a]",
        "x a\nprocedure main\n  x ^= m[a]",
    ] {
        let m = module(src, src);
        let b = build(src, &m, 4);
        for a in edges {
            let s = State::flat(2, &[9, a, 10, 20, 30, 40]).expect("a store");
            for dir in [Dir::Forward, Dir::Backward] {
                let got = b.agrees(&s, dir).map(|e| e.words());
                assert_eq!(got.is_err(), a >= 4, "{src} at {a:#x}");
                if a >= 4 {
                    assert_eq!(got, Err(Stop::Mem));
                }
            }
        }
    }
}

/// An address whose `expr_range` max is below `msize` omits the guard (#490).
/// An address whose max reaches `msize` or may wrap is guarded.
#[test]
fn only_an_address_proven_below_msize_leaves_the_guard_out() {
    let asm = |src: &str, msize| {
        let m = module(src, src);
        build(src, &m, msize).p.asm
    };
    let lit = asm("x\nprocedure main\n  x ^= m[2]", 3);
    assert!(
        !lit.contains("SLTUX") && lit.contains("MXOR r1, ["),
        "{lit}"
    );
    let past = asm("x\nprocedure main\n  x ^= m[3]", 3);
    assert!(
        past.contains("SLTUX") && past.contains("MXOR r1, ["),
        "{past}"
    );
    // a variable address: the guard compares the address's own register,
    // twice, with the same operands
    let var = asm("x a\nprocedure main\n  x <=> m[a]", 3);
    let sltux: Vec<&str> = var.lines().filter(|l| l.contains("SLTUX")).collect();
    assert_eq!(sltux.len(), 2, "{var}");
    assert_eq!(sltux[0], sltux[1], "{var}");
    let ops: Vec<&str> = sltux[0]
        .trim()
        .trim_start_matches("SLTUX ")
        .split(", ")
        .collect();
    assert_eq!(ops[1], "r2", "the address a's home: {var}");
    assert!(ops[0] != ops[2] && !["r1", "r2"].contains(&ops[0]), "{var}");
    // proven bounded expressions omit the guard; off-by-one or wrapping keep it
    for (expr_src, msize, guarded) in [
        ("a & 1", 2, false),
        ("a & 1", 1, true),
        ("32 + (a & 15)", 48, false),
        ("32 + (a & 15)", 47, true),
        ("a >> 29", 8, false),
        ("a >> 29", 7, true),
        ("(a & 3) << 2", 13, false),
        ("(a & 3) << 2", 12, true),
        ("(a & 3) << 31", 4, true),
        ("10 - (a & 3)", 11, false),
        ("10 - (a & 3)", 10, true),
        ("(a & 3) - 1", 10, true),
        ("((a & 1) * 2) & (b & 1)", 2, false),
        ("((a & 1) * 2) & (b & 1)", 1, true),
        ("(a & 2) | (b & 1)", 4, false),
        ("(a & 2) | (b & 1)", 3, true),
        ("(a & 2) ^ (b & 1)", 4, false),
        ("(a & 2) ^ (b & 1)", 3, true),
        ("!a", 2, false),
        ("!a", 1, true),
        ("a == b", 2, false),
        ("a < b", 2, false),
        ("(a & 3) * 3", 10, false),
        ("(a & 3) * 3", 9, true),
        ("(a & 65535) * 100000", 10, true),
        ("(a & 3) + 4294967295", 10, true),
        ("5 - ((1 + (a & 1)) & (1 + (b & 1)))", 6, false),
        ("5 - ((1 + (a & 1)) & (1 + (b & 1)))", 5, true),
        (
            "(3000000005 - (((a & 1) + 1500000000) << 1)) + (3000000005 - (((b & 1) + 1500000000) << 1))",
            11,
            false,
        ),
        (
            "(3000000005 - (((a & 1) + 1500000000) << 1)) + (3000000005 - (((b & 1) + 1500000000) << 1))",
            10,
            true,
        ),
        (
            "((((a & 1) + 1500000000) << 1) - 2999999995) + ((((b & 1) + 1500000000) << 1) - 2999999995)",
            15,
            false,
        ),
        (
            "((((a & 1) + 1500000000) << 1) - 2999999995) + ((((b & 1) + 1500000000) << 1) - 2999999995)",
            14,
            true,
        ),
    ] {
        let src = format!("x a b\nprocedure main\n  x <=> m[{expr_src}]");
        let m = module(&src, &src);
        let b = build(&src, &m, msize);
        assert_eq!(
            !b.p.stubs().is_empty(),
            guarded,
            "{expr_src} at msize {msize}:\n{}",
            b.p.asm
        );
    }
    // an unguarded exchange writes the word back, both ways
    let m = module("lit", "x\nprocedure main\n  x <=> m[1]");
    let b = build("lit", &m, 3);
    assert!(!b.p.asm.contains("SLTUX") && b.p.asm.contains("EXCH r1, ["));
    let s = State::flat(1, &[9, 1, 2, 3]).expect("a store");
    assert_eq!(b.agrees_both_ways(&s), 4);
    let end = b.agrees(&s, Dir::Forward).expect("ends");
    assert_eq!(end.words(), [2, 1, 9, 3]);
    // the literal past the end stops
    let m = module("past", "x\nprocedure main\n  x ^= m[3]");
    let b = build("past", &m, 3);
    let s = State::flat(1, &[0, 1, 2, 3]).expect("a store");
    assert_eq!(b.agrees(&s, Dir::Forward), Err(Stop::Mem));
}

/// Thirty variables (nine in the frame) and a memory of 8 words: the
/// frame, its temporary slots and the stack are at or above `msize`, and
/// exchanges through every memory word, in a procedure called and
/// uncalled, leave every frame word as R-MIR leaves its variable.
#[test]
fn the_frame_and_the_stack_lie_above_msize() {
    let vars: Vec<String> = (0..30).map(|i| format!("v{i}")).collect();
    let src = format!(
        "{}\nprocedure p\n  v29 <=> m[v0];\n  v28 ^= m[v1];\n  v21 <=> m[v0 + 1]\nprocedure main\n  call p;\n  v22 += v29 * v28;\n  uncall p",
        vars.join(" ")
    );
    let m = module("frame", &src);
    let b = build("frame", &m, 8);
    let l = b.p.layout;
    assert!(l.is_spilled() && l.stack_start() >= 8 + 9);
    for i in 0..30 {
        if let Home::Word(a) = l.home(i) {
            assert!(a > 8, "v{i} in word {a}");
        }
    }
    let mut start: Vec<u32> = (0..30).map(|i| 100 + i).collect();
    for (v0, v1) in [(0, 1), (6, 7), (1, 0), (7, 3), (8, 0), (2, 8)] {
        start[0] = v0;
        start[1] = v1;
        let words: Vec<u32> = start.iter().copied().chain(1..=8).collect();
        let s = State::flat(30, &words).expect("a store");
        b.agrees_both_ways(&s);
    }
}

/// An access past `msize` whose address is a frame word (a variable's own
/// home, or another's), with its target in the frame: without a trap
/// stub it would change only frame words and pool registers, which the
/// effect check leaves out; the trace rule (`effect::Trace`) still sees
/// it. Each stops with `SMem`, both ways (review round 2).
#[test]
fn an_access_at_a_frame_word_stops_before_it() {
    let vars: Vec<String> = (0..30).map(|i| format!("v{i}")).collect();
    let pin = "if 1 == 2 then from 1 == 1 do v0 += v1; v2 += v3; v4 += v5; v6 += v7; v8 += v9; v10 += v11; v12 += v13; v14 += v15; v16 += v17; v18 += v19; v20 += 1 loop skip until 1 == 1 else skip fi 1 == 2";
    for st in ["v25 <=> m[v0]", "v25 ^= m[v0]", "v25 <=> m[v0 + 0]"] {
        let src = format!("{}\nprocedure main\n  {st};\n  {pin}", vars.join(" "));
        let m = module(st, &src);
        let b = build(st, &m, 2);
        let home = |i| match b.p.layout.home(i) {
            Home::Word(a) => a,
            Home::Reg(r) => panic!("v{i} in {r}"),
        };
        for addr in [home(25), home(26), 2] {
            let mut w = vec![0u32; 30];
            w[0] = addr;
            w[25] = 111;
            w[26] = 222;
            w.extend([7, 8]);
            let s = State::flat(30, &w).expect("a store");
            for dir in [Dir::Forward, Dir::Backward] {
                assert_eq!(b.agrees(&s, dir), Err(Stop::Mem), "{st} at {addr} {dir:?}");
            }
        }
    }
}

/// An access at address 0xFFFFFFFF stops on a trap stub, which
/// `Compiled::core_stop` tells from an access by its position, not by
/// the address: without the guard the access itself traps `TMem` there,
/// which the trace rule and `core_stop` both refuse.
#[test]
fn an_access_at_all_ones_stops_on_a_stub() {
    for st in ["x <=> m[a]", "x <=> m[a + 0]", "x ^= m[a]"] {
        let src = format!("x a\nprocedure main\n  {st}");
        let m = module(st, &src);
        let b = build(st, &m, 4);
        let s = State::flat(2, &[5, 0xFFFF_FFFF, 1, 2, 3, 4]).expect("a store");
        for dir in [Dir::Forward, Dir::Backward] {
            assert_eq!(b.agrees(&s, dir), Err(Stop::Mem), "{st} {dir:?}");
        }
    }
}

/// A burn of a variable in the frame compiles and runs as R-MIR's, both
/// ways (backward it stops at the horizon).
#[test]
fn a_burn_in_the_frame_runs_as_r_mir() {
    let vars: Vec<String> = (0..30).map(|i| format!("v{i}")).collect();
    let pin = "if 1 == 2 then from 1 == 1 do v0 += v1; v2 += v3; v4 += v5; v6 += v7; v8 += v9; v10 += v11; v12 += v13; v14 += v15; v16 += v17; v18 += v19; v20 += 1 loop skip until 1 == 1 else skip fi 1 == 2";
    let src = format!(
        "{}\nprocedure main\n  {pin};\n  v28 += v29;\n  burn v29",
        vars.join(" ")
    );
    let m = module("burn frame", &src);
    let b = build("burn frame", &m, 0);
    assert!(matches!(b.p.layout.home(29), Home::Word(_)));
    let start: Vec<u32> = (0..30).map(|i| 7 + i).collect();
    let s = State::flat(30, &start).expect("a store");
    assert_eq!(b.agrees_both_ways(&s), 3);
}

/// What this slice does not compile is refused by name: an `uncall` of a
/// procedure that burns (its inverted code would need a forward horizon
/// stop, which PISA-T has no instruction for), a park of a variable in
/// the frame, and a memory too large for the 16-bit stack start.
#[test]
fn what_the_slice_does_not_cover_is_refused() {
    let refused = |src: &str, msize| {
        let m = module(src, src);
        let c = wf::check(&m).expect("checked");
        compile_mem(&c, msize).map(|_| "compiled")
    };
    let unburn = refused("a b\nprocedure p\n  burn a\nprocedure main\n  uncall p", 0);
    assert!(
        matches!(unburn, Err(Error::Unsupported { what: "unburn", .. })),
        "{unburn:?}"
    );
    let vars: Vec<String> = (0..30).map(|i| format!("v{i}")).collect();
    // With park/wake priority (#624), a single parked variable is promoted to
    // a register even with 30 variables; parking > MAX_RESIDENT (21) distinct
    // variables forces one into the frame and is still refused.
    assert!(
        refused(
            &format!("{}\nprocedure main\n  park v29", vars.join(" ")),
            0,
        )
        .is_ok()
    );
    let parks: Vec<String> = (0..22).map(|i| format!("park v{i}")).collect();
    let frame = refused(
        &format!("{}\nprocedure main\n  {}", vars.join(" "), parks.join("; ")),
        0,
    );
    assert!(matches!(frame, Err(Error::Unsupported { .. })), "{frame:?}");
    let big = refused("x a\nprocedure main\n  x <=> m[a]", MAX_BASE + 1);
    assert!(matches!(big, Err(Error::TooMuchMemory { .. })), "{big:?}");
    assert!(refused("x a\nprocedure main\n  x <=> m[a]", MAX_BASE).is_ok());
}

/// `CSWAP` select and 1-temp `rotl=` stop with `Stop::Parked` on parked
/// operands in both `Dir::Forward` and `Dir::Backward`.
#[test]
fn cswap_select_and_rotv_respect_parked_operands() {
    for (name, src) in [
        (
            "cswap park a",
            "a b d\nprocedure main\n  park a;\n  d ^= b ^ ((a < b) * (a ^ b));\n  wake a",
        ),
        (
            "cswap park d",
            "a b d\nprocedure main\n  park d;\n  d ^= b ^ ((a < b) * (a ^ b));\n  wake d",
        ),
    ] {
        let m = module(name, src);
        let b = build(name, &m, 0);
        assert!(b.p.asm.contains("CSWAP "), "expected CSWAP:\n{}", b.p.asm);
        let s = State::flat(3, &[3, 9, 5]).expect("a store");
        for dir in [Dir::Forward, Dir::Backward] {
            assert_eq!(b.agrees(&s, dir), Err(Stop::Parked), "{name} {dir:?}");
        }
    }

    let src2 = "a b d\nprocedure main\n  park d;\n  d rotl= a;\n  wake d";
    let m2 = module("rotv park d", src2);
    let b2 = build("rotv park d", &m2, 0);
    assert!(b2.p.asm.contains("BGTZ "), "expected BGTZ:\n{}", b2.p.asm);
    let s2 = State::flat(3, &[0, 9, 5]).expect("a store");
    for dir in [Dir::Forward, Dir::Backward] {
        assert_eq!(b2.agrees(&s2, dir), Err(Stop::Parked), "rotv {dir:?}");
    }
}
