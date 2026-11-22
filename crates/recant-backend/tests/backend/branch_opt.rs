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
        c.asm.contains("BNZ r1,"),
        "expected direct BNZ r1:\n{}",
        c.asm
    );
    assert!(
        c.asm.contains("CBNZ r1,"),
        "expected direct CBNZ r1:\n{}",
        c.asm
    );
    assert!(
        !c.asm.contains("SLTUX") && !c.asm.contains("XORI"),
        "direct branch must not compute into cond:\n{}",
        c.asm
    );
    for s in c
        .steps
        .iter()
        .filter(|s| matches!(s.at, At::Head | At::Tail))
    {
        assert!(s.insts.is_empty(), "expected empty cond step: {s:?}");
    }
    for (x, want_y) in [(0, 2), (1, 1), (7, 1)] {
        let fwd = c.run(c.load(&[x, 0], Dir::Forward), 1000);
        assert_eq!(fwd, Outcome::Done(vec![x, want_y]));
        let bwd = c.run(c.load(&[x, want_y], Dir::Backward), 1000);
        assert_eq!(bwd, Outcome::Done(vec![x, 0]));
    }

    // 2. Inverted `if x` via `uncall`: `inv(then)` is also deferred out-of-line
    // so both `BNZ` and `CBNZ` in `p0_inv` test `r1` directly.
    let (_, inv) = build(
        "x y\nprocedure f\n  if x then y += 1 else y += 2 fi x\nprocedure main\n  uncall f\n",
        0,
    );
    assert!(
        !inv.asm.contains("SLTUX") && !inv.asm.contains("XORI"),
        "inverted if should also branch directly on r1:\n{}",
        inv.asm
    );
    assert_eq!(
        inv.run(inv.load(&[0, 10], Dir::Forward), 1000),
        Outcome::Done(vec![0, 8])
    );
    assert_eq!(
        inv.run(inv.load(&[3, 10], Dir::Forward), 1000),
        Outcome::Done(vec![3, 9])
    );
}

#[test]
fn direct_branches_cover_all_five_forms_and_assertions() {
    let cases = [
        ("v", "if x then y += 1 else y += 2 fi x"),
        ("!!v", "if !!x then y += 1 else y += 2 fi !!x"),
        (
            "!(v == 0)",
            "if !(x == 0) then y += 1 else y += 2 fi !(x == 0)",
        ),
        ("!v", "if !x then y += 1 else y += 2 fi !x"),
        ("v == 0", "if x == 0 then y += 1 else y += 2 fi x == 0"),
    ];
    for (label, body) in cases {
        let (_, c) = build(&format!("x y\nprocedure main\n  {body}\n"), 0);
        assert!(
            c.asm.contains("BNZ r1,"),
            "{label}: expected direct BNZ r1:\n{}",
            c.asm
        );
        for x in [0u32, 1, 5] {
            let fwd = c.run(c.load(&[x, 0], Dir::Forward), 1000);
            let Outcome::Done(end) = fwd else {
                panic!("{label}({x}): {fwd:?}");
            };
            let bwd = c.run(c.load(&end, Dir::Backward), 1000);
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
    assert!(c.asm.contains("BNZ r1,") && c.asm.contains("CBNZ r2,"));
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
    // Memory-backed module (`msize > 0`): must NOT branch directly on r1.
    let (_, mem_c) = build(
        "x y\nprocedure main\n  if x then y <=> m[0] else y += 1 fi x\n",
        1,
    );
    let cond_reg = mem_c.layout.cond();
    assert!(
        mem_c.asm.contains(&format!("BNZ {cond_reg},")),
        "memory module must branch on {cond_reg}:\n{}",
        mem_c.asm
    );
    assert!(
        !mem_c.asm.contains("BNZ r1,") && !mem_c.asm.contains("CBNZ r1,"),
        "memory module must not branch directly on r1:\n{}",
        mem_c.asm
    );

    // Park/wake module (`msize == 0`, `stops == true`): must NOT branch directly on r1.
    let (_, park_c) = build(
        "x y\nprocedure main\n  if x then park y else y += 1 fi x\n",
        0,
    );
    assert!(
        !park_c.asm.contains("BNZ r1,") && !park_c.asm.contains("CBNZ r1,"),
        "park module must not branch directly on r1:\n{}",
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
    let ma = parse_mod("v0 == 0");
    let mb = parse_mod("v0");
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
