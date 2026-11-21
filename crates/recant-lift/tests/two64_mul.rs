//! The two-word 64-bit product (#496, `recant_lift::two64`): the real
//! program `quant::saturating_rounding_doubling_high_mul` (gemmlowp's
//! `SaturatingRoundingDoublingHighMul`: the `i64` product of two `sext`
//! words, `icmp sgt`, `select`, `sdiv` by `2^31`), its three copies (the
//! workloads crate, the kernels fixture's `kernels::quant`, and the
//! fixture's `kernels::refused_wide`, which inlines it), lifted and run on
//! the R-MIR interpreter and the backend's emulator, forward and backward,
//! against the workload's own function at every pair of 13 edge words and
//! 200 other pairs; on core.bend; and the near misses (rustc's IR with one
//! line changed), each refused by name. The checker's twins are in
//! recant-smt's `tests/certs/two64_mul.rs`.

#[allow(dead_code)] // the fixture's other helpers serve kernels.rs
mod support;
#[allow(dead_code)] // the checker's refusals serve recant-smt
#[path = "support/two64_ir.rs"]
mod two64_ir;

use recant_backend::exec::Outcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::Lifted;
use recant_lift_kernels::quant;
use std::path::Path;
use support::{check, ir, words};

const SRDHM: &str = "quant::saturating_rounding_doubling_high_mul";

/// The workloads crate's `quant` module alone, compiled as the crate
/// `workloads` (its IR is the workloads crate's for this function).
fn workloads_ir() -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("workloads-quant-mul-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("tmpdir");
        let quant = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../recant-workloads/src/quant.rs")
            .canonicalize()
            .expect("quant.rs");
        let src = dir.join("lib.rs");
        let root =
            format!("#![no_std]\nextern crate alloc;\n#[path = {quant:?}]\npub mod quant;\n");
        std::fs::write(&src, root).expect("write the crate root");
        let text = ir::compile_crate_host(src.to_str().expect("utf8"), "workloads", 0);
        std::fs::remove_dir_all(&dir).ok();
        text
    })
}

/// The three copies of the real program: the IR and the path.
fn copies() -> [(&'static str, String); 3] {
    [
        (ir::ir_host(), format!("kernels::{SRDHM}")),
        (ir::ir_host(), "kernels::refused_wide".to_string()),
        (workloads_ir(), format!("workloads::{SRDHM}")),
    ]
}

/// The input pairs: every pair of 13 edge words (the ends, `±2^30`, `±1`,
/// 0, and the words whose product's rounding is a tie), then 200 pairs.
fn pairs() -> Vec<(i32, i32)> {
    let edges = [
        i32::MIN,
        i32::MIN + 1,
        -(1 << 30),
        -2,
        -1,
        0,
        1,
        2,
        1 << 30,
        (1 << 30) + 1,
        i32::MAX - 1,
        i32::MAX,
        1 << 15,
    ];
    let mut out: Vec<(i32, i32)> = edges
        .iter()
        .flat_map(|a| edges.iter().map(move |b| (*a, *b)))
        .collect();
    let ws = words(400, 4960);
    out.extend(ws.chunks(2).map(|p| (p[0] as i32, p[1] as i32)));
    out
}

/// Each copy lifts, and on the interpreter and the emulator it equals the
/// workload's function at every pair of [`pairs`], forward, and backward
/// from each end.
#[test]
fn the_doubling_high_mul_runs_on_the_interpreter_and_the_emulator() {
    for (ir, path) in copies() {
        let l: Lifted = recant_lift::lift(ir, &path).unwrap_or_else(|e| panic!("{path}: {e}"));
        assert_eq!(l.inputs, [32, 32], "{path}");
        let st = &l.stats;
        assert_eq!(
            (st.compute, st.ancillas, st.rmir_instructions),
            (26, 17, 53),
            "{path}"
        );
        let c = recant_backend::compile(&l.checked().expect("checked")).expect("compiles");
        assert_eq!(
            c.program.machine.prog.len(),
            MUL_WORDS,
            "{path}: static words"
        );
        let mut runs = 0;
        for (a, b) in pairs() {
            let want = quant::saturating_rounding_doubling_high_mul(a, b) as u32;
            let args = [a as u32, b as u32];
            check(&l, &path, &args, want, 64);
            let start = l.store(&args);
            let mut end = start.clone();
            end[l.outputs[0]] = want;
            let fwd = c.run(c.load(&start, EmuDir::Forward), 1_000_000);
            assert_eq!(fwd, Outcome::Done(end.clone()), "{path}({a}, {b})");
            let back = c.run(c.load(&end, EmuDir::Backward), 1_000_000);
            assert_eq!(back, Outcome::Done(start), "{path}({a}, {b}) backward");
            runs += 1;
        }
        assert_eq!(runs, 13 * 13 + 200, "{path}");
    }
}

/// The PISA-T static words of each copy.
const MUL_WORDS: usize = 376;

/// The workloads copy on core.bend's `exec` (Bend 2): from each start
/// forward (then backward from its outcome) and backward from the golden
/// end, the same stores as the interpreter. Run it with `cargo test -p
/// recant-lift --test two64_mul -- --ignored core_bend`.
#[test]
#[ignore = "needs Bend 2 (bun); run with --ignored"]
fn the_doubling_high_mul_runs_on_core_bend() {
    use recant_syntax::corebend::{Exec, exec_all};
    use recant_syntax::runs::Outcome as Core;
    let (ir, path) = &copies()[2];
    let l = recant_lift::lift(ir, path).expect("lifts");
    let t = recant_syntax::lower::lower(&l.program).expect("core terms");
    let (mut execs, mut want) = (Vec::new(), Vec::new());
    for (a, b) in [
        (i32::MIN, i32::MIN),
        (i32::MIN, i32::MAX),
        (0x1234_5678, -0x0765_4321),
        (1 << 15, 1 << 15),
    ] {
        let args = [a as u32, b as u32];
        let start = l.store(&args);
        let mut end = start.clone();
        end[l.outputs[0]] = quant::saturating_rounding_doubling_high_mul(a, b) as u32;
        let mk = |inverse: bool, and_back: bool, s: &[u32]| Exec {
            procs: t.procs.clone(),
            prog: t.prog.clone(),
            inverse,
            and_back,
            fuel: recant_lift::FUEL,
            budget: 64,
            start: s.to_vec(),
            vars: t.vars,
        };
        execs.push(mk(false, true, &start));
        execs.push(mk(true, false, &end));
        want.push(vec![Core::Ok(end), Core::Ok(start.clone())]);
        want.push(vec![Core::Ok(start)]);
    }
    let core = include_str!("../../../spec/core/core.bend");
    let got = exec_all(core, &execs, "recant-lift-two64-mul").unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(got, want);
}

/// The near misses, rustc's IR with one line changed: each is refused by
/// the two-word reading by name, and `lift` refuses it with the 32-bit
/// reading's refusal (the two-word reading adds nothing to it).
#[test]
fn near_misses_of_the_product_are_refused() {
    let path = format!("kernels::{SRDHM}");
    let mut n = 0;
    for nm in two64_ir::mul_near_misses(ir::ir_host()) {
        let e = match recant_lift::two64::read(&nm.ir, &path) {
            Err(e) => e.to_string(),
            Ok(_) => panic!("{}: read as two words", nm.what),
        };
        assert!(
            e.contains(nm.lifter),
            "{}: {:?} not in {e}",
            nm.what,
            nm.lifter
        );
        let first = recant_lift::lift(&nm.ir, &path).expect_err(nm.what);
        assert!(
            !first.to_string().contains("two-word"),
            "{}: {first}",
            nm.what
        );
        n += 1;
    }
    assert_eq!(n, 9);
}

/// Constant-multiplier `two64` `mul i64` specializations (#672): `Const * Const`,
/// `0`, `1`, `2..=0xffff` (12-instruction 3-multiply `mul_u16`), `k > 0xffff`
/// with `khi == 0` and `khi != 0`, and swapped `Const * Var`. Each agrees with
/// native 64-bit wrapping multiplication on both the R-MIR interpreter and the
/// PISA-T emulator, forward and backward, and `k <= 0xffff` uses strictly fewer
/// ancillas and PISA-T words than general `Var * Var`.
#[test]
fn constant_multipliers_match_native_forward_and_backward() {
    const DL: &str = r#"target datalayout = "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128""#;
    let mk_ir = |lhs: &str, rhs: &str| {
        format!(
            "{DL}\ndefine noundef i32 @m(i64 noundef %x, i1 noundef %hi) unnamed_addr {{\nstart:\n  %r = mul i64 {lhs}, {rhs}\n  %s1 = lshr i64 %r, 16\n  %s2 = lshr i64 %s1, 16\n  %rhi = trunc i64 %s2 to i32\n  %rlo = trunc i64 %r to i32\n  %out = select i1 %hi, i32 %rhi, i32 %rlo\n  ret i32 %out\n}}\n"
        )
    };
    let sample_xs: [u64; 10] = [
        0,
        1,
        2,
        0xffff,
        0x1_0000,
        0xffff_ffff,
        1u64 << 32,
        0x7fff_ffff_ffff_ffff,
        0x8000_0000_0000_0000,
        0x1234_5678_9abc_def0,
    ];
    let constants: [u64; 8] = [
        0,
        1,
        2,
        5,
        0xffff,
        0x0001_0000,
        0xdead_beef,
        0xdead_beef_cafe_babe,
    ];
    let general_ir = format!(
        "{DL}\ndefine noundef i32 @mg(i64 noundef %x, i64 noundef %y, i1 noundef %hi) unnamed_addr {{\nstart:\n  %r = mul i64 %x, %y\n  %s1 = lshr i64 %r, 16\n  %s2 = lshr i64 %s1, 16\n  %rhi = trunc i64 %s2 to i32\n  %rlo = trunc i64 %r to i32\n  %out = select i1 %hi, i32 %rhi, i32 %rlo\n  ret i32 %out\n}}\n"
    );
    let lg = recant_lift::lift(&general_ir, "mg").expect("general mul lifts");
    let cg = recant_backend::compile(&lg.checked().expect("wf")).expect("compiles");

    for &k in &constants {
        let k_lit = (k as i64).to_string();
        for (tag, ir) in [
            (format!("var*{k:#x}"), mk_ir("%x", &k_lit)),
            (format!("{k:#x}*var"), mk_ir(&k_lit, "%x")),
        ] {
            let l = recant_lift::lift(&ir, "m").unwrap_or_else(|e| panic!("{tag}: {e}"));
            let c = recant_backend::compile(&l.checked().expect("wf")).expect("compiles");
            if k <= 0xffff {
                assert!(
                    l.stats.ancillas < lg.stats.ancillas
                        && c.program.machine.prog.len() < cg.program.machine.prog.len(),
                    "{tag}: expected compact lowering vs general mul"
                );
            }
            for &x in &sample_xs {
                let want = x.wrapping_mul(k);
                for (hi, want_w) in [(0u32, want as u32), (1u32, (want >> 32) as u32)] {
                    let args = [x as u32, (x >> 32) as u32, hi];
                    let start = l.store(&args);
                    let mut end = start.clone();
                    end[l.outputs[0]] = want_w;
                    let mir_fwd = recant_mir::interp::run(
                        &l.checked().expect("wf"),
                        recant_mir::ir::Dir::Forward,
                        recant_lift::FUEL,
                        64,
                        &start,
                    )
                    .expect("mir fwd");
                    assert_eq!(mir_fwd, end, "{tag}({x:#x}, hi={hi}) mir fwd");
                    let emu_fwd = c.run(c.load(&start, EmuDir::Forward), 1_000_000);
                    assert_eq!(
                        emu_fwd,
                        Outcome::Done(end.clone()),
                        "{tag}({x:#x}, hi={hi}) emu fwd"
                    );
                    let emu_bwd = c.run(c.load(&end, EmuDir::Backward), 1_000_000);
                    assert_eq!(
                        emu_bwd,
                        Outcome::Done(start),
                        "{tag}({x:#x}, hi={hi}) emu bwd"
                    );
                }
            }
        }
    }

    // Const * Const case.
    let cc_ir = format!(
        "{DL}\ndefine noundef i32 @cc(i64 noundef %x, i1 noundef %hi) unnamed_addr {{\nstart:\n  %r = mul i64 1311768467463790320, -81985529216486896\n  %s1 = lshr i64 %r, 16\n  %s2 = lshr i64 %s1, 16\n  %rhi = trunc i64 %s2 to i32\n  %rlo = trunc i64 %r to i32\n  %out = select i1 %hi, i32 %rhi, i32 %rlo\n  ret i32 %out\n}}\n"
    );
    let lcc = recant_lift::lift(&cc_ir, "cc").expect("const*const lifts");
    let want = 1311768467463790320u64.wrapping_mul((-81985529216486896i64) as u64);
    for (hi, want_w) in [(0u32, want as u32), (1u32, (want >> 32) as u32)] {
        let start = lcc.store(&[0, 0, hi]);
        let end = recant_mir::interp::run(
            &lcc.checked().expect("wf"),
            recant_mir::ir::Dir::Forward,
            recant_lift::FUEL,
            64,
            &start,
        )
        .expect("cc fwd");
        assert_eq!(end[lcc.outputs[0]], want_w, "cc hi={hi}");
    }
}
