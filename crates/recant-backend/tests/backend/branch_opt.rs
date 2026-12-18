//! Out-of-line `if` arm layout and direct resident-variable branches (#692).

use recant_backend::exec::Outcome;
use recant_backend::regs::Home;
use recant_backend::size::{Sizes, Whole};
use recant_backend::{At, Compiled, compile, compile_mem};
use recant_emu::machine::Dir;
use recant_mir::lower::lower;
use recant_mir::wf;

fn build(src: &str, msize: u32) -> (recant_mir::ir::Module, Compiled) {
    let p = recant_syntax::parse(src).expect("parses");
    let m = lower(&p).expect("lowers");
    let c = wf::check(&m).expect("well formed");
    let compiled = compile_mem(&c, msize).expect("compiles");
    (m, compiled)
}

fn has_instr(asm: &str, needle: &str) -> bool {
    asm.lines().any(|l| {
        let body = l.split_once(':').map_or(l, |(_, rest)| rest).trim_start();
        body.starts_with(needle)
    })
}

fn assert_all_cond_steps_empty(c: &Compiled, label: &str) {
    for s in c
        .steps
        .iter()
        .filter(|s| matches!(s.at, At::Head | At::Tail))
    {
        assert!(
            s.insts.is_empty(),
            "{label}: expected empty cond step: {s:?}\n{}",
            c.asm
        );
    }
}

#[test]
fn out_of_line_if_and_direct_resident_branches_emit_zero_cond_code() {
    // 1. Forward `if x`: `then` arm is deferred out-of-line so `else` falls
    // through (`negate = false`), and both `BNZ` and `CBNZ` test `x` (r1)
    // directly with empty head/tail condition steps.
    let (_, c) = build(
        "x y\nprocedure main\n  if x then y += 1 else y += 2 fi x\n",
        0,
    );
    assert!(
        has_instr(&c.asm, "BNZ r1,"),
        "expected direct BNZ r1:\n{}",
        c.asm
    );
    assert!(
        has_instr(&c.asm, "CBNZ r1,"),
        "expected direct CBNZ r1:\n{}",
        c.asm
    );
    assert!(
        !c.asm.contains("SLTUX") && !c.asm.contains("XORI"),
        "direct branch must not compute into cond:\n{}",
        c.asm
    );
    assert_all_cond_steps_empty(&c, "forward if x");
    for (x, want_y) in [(0, 2), (1, 1), (7, 1)] {
        let fwd = c.run(c.load(&[x, 0], Dir::Forward), 1000);
        assert_eq!(fwd, Outcome::Done(vec![x, want_y]));
        let bwd = c.run(c.load(&[x, want_y], Dir::Backward), 1000);
        assert_eq!(bwd, Outcome::Done(vec![x, 0]));
    }

    // 2. Inverted `if` via `uncall`: both `!prefers_negate` (`x`) and
    // `prefers_negate` (`!x`) defer one arm out-of-line so both `BNZ` and
    // `CBNZ` in `p0_inv` test `r1` directly with zero cond instructions.
    for (label, cond, want_zero, want_nz) in [("inv x", "x", 8, 9), ("inv !x", "!x", 9, 8)] {
        let (_, inv) = build(
            &format!(
                "x y\nprocedure f\n  if {cond} then y += 1 else y += 2 fi {cond}\nprocedure main\n  uncall f\n"
            ),
            0,
        );
        assert!(
            has_instr(&inv.asm, "BNZ r1,") && has_instr(&inv.asm, "CBNZ r1,"),
            "{label}: expected direct BNZ r1 and CBNZ r1:\n{}",
            inv.asm
        );
        assert!(
            !inv.asm.contains("SLTUX") && !inv.asm.contains("XORI"),
            "{label}: inverted if should branch directly on r1:\n{}",
            inv.asm
        );
        assert_all_cond_steps_empty(&inv, label);
        assert_eq!(
            inv.run(inv.load(&[0, 10], Dir::Forward), 1000),
            Outcome::Done(vec![0, want_zero])
        );
        assert_eq!(
            inv.run(inv.load(&[3, 10], Dir::Forward), 1000),
            Outcome::Done(vec![3, want_nz])
        );
    }
}

#[test]
fn direct_branches_cover_all_five_forms_and_assertions() {
    let cases = [
        ("v", "if x then y += 1 else y += 2 fi x", 2, 1),
        ("!!v", "if !!x then y += 1 else y += 2 fi !!x", 2, 1),
        (
            "!(v == 0)",
            "if !(x == 0) then y += 1 else y += 2 fi !(x == 0)",
            2,
            1,
        ),
        (
            "!(0 == v)",
            "if !(0 == x) then y += 1 else y += 2 fi !(0 == x)",
            2,
            1,
        ),
        ("!v", "if !x then y += 1 else y += 2 fi !x", 1, 2),
        (
            "v == 0",
            "if x == 0 then y += 1 else y += 2 fi x == 0",
            1,
            2,
        ),
        (
            "0 == v",
            "if 0 == x then y += 1 else y += 2 fi 0 == x",
            1,
            2,
        ),
    ];
    for (label, body, want_zero, want_nz) in cases {
        let (_, c) = build(&format!("x y\nprocedure main\n  {body}\n"), 0);
        assert!(
            has_instr(&c.asm, "BNZ r1,"),
            "{label}: expected direct BNZ r1:\n{}",
            c.asm
        );
        assert!(
            has_instr(&c.asm, "CBNZ r1,"),
            "{label}: expected direct CBNZ r1:\n{}",
            c.asm
        );
        assert!(
            !c.asm.contains("SLTUX") && !c.asm.contains("XORI") && !c.asm.contains("XOR "),
            "{label}: both fork and join must omit cond compute/clear:\n{}",
            c.asm
        );
        assert_all_cond_steps_empty(&c, label);
        for (x, want) in [(0u32, want_zero), (1, want_nz), (5, want_nz)] {
            let fwd = c.run(c.load(&[x, 0], Dir::Forward), 1000);
            assert_eq!(fwd, Outcome::Done(vec![x, want]), "{label}({x}) forward");
            let bwd = c.run(c.load(&[x, want], Dir::Backward), 1000);
            assert_eq!(bwd, Outcome::Done(vec![x, 0]), "{label}({x}) backward");
        }
    }

    // False exit assertion on direct `CBNZ r2` reports `Outcome::Assert`
    // forward, and false entry assertion on direct `BNZ r1` reports
    // `Outcome::Assert` backward.
    let (_, c) = build(
        "x y\nprocedure main\n  if x then y += 1 else y += 2 fi y\n",
        0,
    );
    assert!(has_instr(&c.asm, "BNZ r1,") && has_instr(&c.asm, "CBNZ r2,"));
    assert!(matches!(
        c.run(c.load(&[0, 0], Dir::Forward), 1000),
        Outcome::Assert(_)
    ));
    assert!(matches!(
        c.run(c.load(&[0, 1], Dir::Backward), 1000),
        Outcome::Assert(_)
    ));
}

#[test]
fn memory_and_spilled_var_branches_use_cond_register() {
    // Memory-backed module (`msize > 0`): branches directly on resident
    // r1 (#784), with no condition register code.
    let (_, mem_c) = build(
        "x y\nprocedure main\n  if x then y <=> m[0] else y += 1 fi x\n",
        1,
    );
    let cond_reg = mem_c.layout.cond();
    assert!(
        mem_c.asm.contains("BNZ r1,") && mem_c.asm.contains("CBNZ r1,"),
        "memory module must branch directly on r1:\n{}",
        mem_c.asm
    );
    assert!(
        !mem_c.asm.contains(&format!("BNZ {cond_reg},")),
        "memory module must not branch on {cond_reg}:\n{}",
        mem_c.asm
    );

    // Park/wake module (`msize == 0`, `stops == true`): directly on r1 too.
    let (_, park_c) = build(
        "x y\nprocedure main\n  if x then park y else y += 1 fi x\n",
        0,
    );
    assert!(
        park_c.asm.contains("BNZ r1,") && park_c.asm.contains("CBNZ r1,"),
        "park module must branch directly on r1:\n{}",
        park_c.asm
    );

    // Spilled words-only module: touch v0..v21 so weighted allocation (#624)
    // keeps them resident and spills v29. Resident v0 branches directly;
    // spilled v29 uses `layout.cond()`.
    let vars: Vec<String> = (0..30).map(|i| format!("v{i}")).collect();
    let hot: Vec<String> = (0..22)
        .flat_map(|i| std::iter::repeat_n(format!("v{i} += 1"), 10))
        .collect();
    let src = format!(
        "{}\nprocedure main\n  {};\n  if v0 then v1 += 1 else v1 += 2 fi v0;\n  if v29 then v1 += 3 else v1 += 4 fi v29\n",
        vars.join(" "),
        hot.join("; ")
    );
    let (_, sp) = build(&src, 0);
    assert!(sp.layout.is_spilled());
    let Home::Reg(r_v0) = sp.layout.home(0) else {
        panic!("v0 should be resident");
    };
    assert!(
        matches!(sp.layout.home(29), Home::Word(_)),
        "v29 should be spilled"
    );
    assert!(
        sp.asm.contains(&format!("BNZ {r_v0},")),
        "resident v0 should branch directly:\n{}",
        sp.asm
    );
    assert!(
        sp.asm.contains(&format!("BNZ {},", sp.layout.cond())),
        "spilled v29 should branch via cond:\n{}",
        sp.asm
    );
}

#[test]
fn sizes_recount_falls_back_to_whole_when_polarity_changes_emission_order() {
    let parse_mod = |cond: &str| {
        let src =
            format!("v0 v1\nprocedure main\n  if {cond} then v1 += 1 else v1 += 2 fi {cond}\n");
        let p = recant_syntax::parse(&src).expect("parses");
        lower(&p).expect("lowers")
    };
    for (from, to) in [("v0 == 0", "v0"), ("!(v0 == 0)", "v0 == 0")] {
        let ma = parse_mod(from);
        let mb = parse_mod(to);
        let a = wf::check(&ma).expect("checked");
        let b = wf::check(&mb).expect("checked");
        let sizes = Sizes::of(&a).expect("sizes");
        assert_eq!(
            sizes.local(b.module(), None).expect_err("order changed"),
            Whole::Shape
        );
        let recounted = sizes.recount(&b, None).expect("recount");
        let whole = compile(&b).expect("compile").program.machine.prog.len();
        assert_eq!(recounted.len(), whole);
    }
}

/// The lifter's one-iteration mark `from k == 0 do k += 1 loop skip until 1`
/// (`recant_lift::rules::mark`) and the inverse it emits in a Bennett
/// uncompute half, `from 1 do k -= 1 loop skip until k == 0` (#743): the
/// return part, whose back edge never completes, is laid out out-of-line,
/// so the exit label falls through and the literal computes nothing (`!1`
/// is 0), while a false assertion still stops the run.
#[test]
fn single_trip_mark_exits_fall_through_and_keep_the_entry_assertion() {
    let cases = [
        (
            "mark",
            "from k == 0 do k += 1 loop skip until 1",
            [0, 0],
            [1, 5],
            [1, 0],
            [2, 5],
        ),
        (
            "inverse",
            "from 1 do k -= 1 loop skip until k == 0",
            [1, 0],
            [0, 5],
            [2, 0],
            [1, 5],
        ),
    ];
    for (label, mark, start, end, bad_fwd, bad_bwd) in cases {
        let (_, c) = build(&format!("k y\nprocedure main\n  {mark};\n  y += 5\n"), 0);
        assert!(
            !c.asm.contains("XORI") && !c.asm.contains("SLTUX"),
            "{label}: the literal must compute nothing:\n{}",
            c.asm
        );
        // Strip labels as `has_instr` does: with the return part deferred out
        // of line, the exit falls through without a BRA/CBRA pair, leaving
        // exactly four branch/come-from instructions (CBNZ, BNZ, CBRA, BRA),
        // and the post-loop `ADDI r2, 5` precedes the deferred return block.
        let branches: Vec<&str> = c
            .asm
            .lines()
            .filter_map(|l| {
                let body = l.split_once(':').map_or(l, |(_, rest)| rest).trim_start();
                let op = body.split_whitespace().next()?;
                matches!(op, "BNZ" | "CBNZ" | "BRA" | "CBRA").then_some(op)
            })
            .collect();
        assert_eq!(
            branches,
            ["CBNZ", "BNZ", "CBRA", "BRA"],
            "{label}: exit must fall through with only 4 branch ops:\n{}",
            c.asm
        );
        let after_loop = c
            .asm
            .lines()
            .position(|l| l.contains("ADDI r2, 5"))
            .expect("y += 5");
        let deferred_ret = c
            .asm
            .lines()
            .position(|l| {
                l.split_once(':')
                    .map_or(l, |(_, rest)| rest)
                    .trim_start()
                    .starts_with("CBRA")
            })
            .expect("deferred return CBRA");
        assert!(
            after_loop < deferred_ret,
            "{label}: exit block (line {after_loop}) must precede deferred return (line {deferred_ret}):\n{}",
            c.asm
        );
        assert_all_cond_steps_empty(&c, label);
        assert_eq!(
            c.run(c.load(&start, Dir::Forward), 1000),
            Outcome::Done(end.to_vec())
        );
        assert_eq!(
            c.run(c.load(&end, Dir::Backward), 1000),
            Outcome::Done(start.to_vec())
        );
        // Forward from bad state: mark fails at loop top; inverse takes the
        // out-of-line return part and fails at `from 1`.
        assert!(
            matches!(
                c.run(c.load(&bad_fwd, Dir::Forward), 1000),
                Outcome::Assert(_)
            ),
            "{label}: a false forward assertion must stop:\n{}",
            c.asm
        );
        // Backward from bad end state: mark takes the out-of-line return part
        // in reverse and fails at `until 1`; inverse fails at `until k == 0`.
        assert!(
            matches!(
                c.run(c.load(&bad_bwd, Dir::Backward), 1000),
                Outcome::Assert(_)
            ),
            "{label}: a false backward assertion must stop:\n{}",
            c.asm
        );
    }
}

/// #784: a loop exiting on `v == 0` defers its return part in a memory
/// module (park flags) only, so its exit branches directly on `v`'s
/// register; a words-only module keeps its order and branches on the
/// condition register. `Sizes` counts both as compiled, and a recount
/// whose exit stops being a zero equality falls back to the whole compile
/// in the memory module only (the shape predicate tracks `stops`).
#[test]
fn zero_eq_loop_exits_defer_in_memory_modules_only() {
    let src = |exit: &str, park: bool| {
        let tail = if park { ";\n  park y" } else { "" };
        format!("x y\nprocedure main\n  from y == 0 do y += 1 loop x -= 1 until {exit}{tail}\n")
    };
    let module = |s: &str| lower(&recant_syntax::parse(s).expect("parses")).expect("lowers");
    for park in [true, false] {
        let (_, c) = build(&src("x == 0", park), 0);
        assert_eq!(c.uses_memory(), park);
        let via_cond = c.asm.contains(&format!("BNZ {},", c.layout.cond()));
        assert_eq!(via_cond, !park, "park {park}:\n{}", c.asm);
        assert_eq!(c.asm.contains("BNZ r1,"), park, "park {park}:\n{}", c.asm);
        let ma = module(&src("x == 0", park));
        let sizes = Sizes::of(&wf::check(&ma).expect("checked")).expect("sizes");
        assert_eq!(sizes.len(), c.program.machine.prog.len(), "park {park}");
        let mb = module(&src("!x", park));
        let local = sizes.local(&mb, None);
        match park {
            true => assert_eq!(local.expect_err("order changed"), Whole::Shape),
            false => assert!(local.is_ok(), "park {park}: {:?}", local.err()),
        }
        let start = c.load(&[3, 0], Dir::Forward);
        assert!(
            matches!(c.run(start, 10_000), Outcome::Done(_)),
            "park {park}"
        );
    }
}

#[test]
fn forward_single_trip_if_defers_else_only_when_join_prefers_negate() {
    let line_of = |asm: &str, needle: &str| {
        asm.lines()
            .position(|l| l.contains(needle))
            .unwrap_or_else(|| panic!("missing `{needle}`:\n{asm}"))
    };
    let (_, empty_assert) = build(
        "x\nprocedure main\n  if 1 then skip else skip fi x == 0\n",
        0,
    );
    assert!(
        has_instr(&empty_assert.asm, "CBNZ r1,")
            && !empty_assert.asm.contains("SLTUX")
            && !empty_assert.asm.contains("XORI"),
        "empty assert x == 0 must branch directly:\n{}",
        empty_assert.asm
    );
    assert_all_cond_steps_empty(&empty_assert, "empty assert x == 0");
    let mut steps = 0u64;
    assert_eq!(
        empty_assert.run_seen(empty_assert.load(&[0], Dir::Forward), 100, |_| steps += 1),
        Outcome::Done(vec![0])
    );
    assert_eq!(steps, 3, "BNZ + CBNZ + HALT:\n{}", empty_assert.asm);
    assert!(matches!(
        empty_assert.run(empty_assert.load(&[5], Dir::Forward), 100),
        Outcome::Assert(_)
    ));
    assert!(matches!(
        empty_assert.run(empty_assert.load(&[5], Dir::Backward), 100),
        Outcome::Assert(_)
    ));

    for (label, join) in [("x == 0", "x == 0"), ("0 == x", "0 == x"), ("!x", "!x")] {
        let (_, c) = build(
            &format!("x y\nprocedure main\n  if 1 then y += 1 else y += 7 fi {join}\n"),
            0,
        );
        assert!(
            has_instr(&c.asm, "CBNZ r1,")
                && !c.asm.contains("SLTUX")
                && !c.asm.contains("XORI")
                && !c.asm.contains("XOR "),
            "{label}: expected inline then and direct CBNZ r1:\n{}",
            c.asm
        );
        assert_all_cond_steps_empty(&c, label);
        assert!(
            line_of(&c.asm, "ADDI r2, 1") < line_of(&c.asm, "ADDI r2, 7"),
            "{label}: then arm must precede deferred else arm:\n{}",
            c.asm
        );
        assert_eq!(
            c.run(c.load(&[0, 10], Dir::Forward), 1000),
            Outcome::Done(vec![0, 11]),
            "{label} forward"
        );
        assert_eq!(
            c.run(c.load(&[0, 11], Dir::Backward), 1000),
            Outcome::Done(vec![0, 10]),
            "{label} backward"
        );
        assert!(matches!(
            c.run(c.load(&[5, 10], Dir::Forward), 1000),
            Outcome::Assert(_)
        ));
        assert!(matches!(
            c.run(c.load(&[5, 10], Dir::Backward), 1000),
            Outcome::Assert(_)
        ));
    }

    let (_, stop_lit) = build(
        "x y\nprocedure main\n  if 1 then y += 1 else y += 7 fi 0\n",
        0,
    );
    assert!(
        line_of(&stop_lit.asm, "ADDI r2, 7") < line_of(&stop_lit.asm, "ADDI r2, 1"),
        "fi 0 must keep else inline and then deferred:\n{}",
        stop_lit.asm
    );
    assert!(
        stop_lit.asm.contains("XORI"),
        "fi 0 keeps entry literal compute:\n{}",
        stop_lit.asm
    );
    assert!(matches!(
        stop_lit.run(stop_lit.load(&[0, 10], Dir::Forward), 1000),
        Outcome::Assert(_)
    ));
    assert!(matches!(
        stop_lit.run(stop_lit.load(&[0, 10], Dir::Backward), 1000),
        Outcome::Assert(_)
    ));

    let (_, cmp_join) = build(
        "x y z\nprocedure main\n  if 1 then z += 1 else z += 7 fi x < y\n",
        0,
    );
    assert!(
        line_of(&cmp_join.asm, "ADDI r3, 7") < line_of(&cmp_join.asm, "ADDI r3, 1"),
        "fi x < y must keep else inline and then deferred:\n{}",
        cmp_join.asm
    );
    assert!(
        cmp_join.asm.contains("XORI") && cmp_join.asm.contains("SLTUX"),
        "fi x < y keeps existing cond compute:\n{}",
        cmp_join.asm
    );
    assert_eq!(
        cmp_join.run(cmp_join.load(&[1, 2, 10], Dir::Forward), 1000),
        Outcome::Done(vec![1, 2, 11])
    );
    assert_eq!(
        cmp_join.run(cmp_join.load(&[1, 2, 11], Dir::Backward), 1000),
        Outcome::Done(vec![1, 2, 10])
    );
    assert!(matches!(
        cmp_join.run(cmp_join.load(&[2, 1, 10], Dir::Forward), 1000),
        Outcome::Assert(_)
    ));
}
