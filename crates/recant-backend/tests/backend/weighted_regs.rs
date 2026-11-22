//! Loop-weighted resident register allocation tests (#624).

use recant_backend::exec::Outcome;
use recant_backend::regs::{Home, Layout, MAX_RESIDENT, weights};
use recant_backend::{Compiled, Error, compile};
use recant_emu::machine::Dir as EmuDir;
use recant_mir::interp::run;
use recant_mir::ir::{Dir, Module};
use recant_mir::{lower::lower, wf};
use std::collections::BTreeSet;

fn module(src: &str) -> Module {
    lower(&recant_syntax::parse(src).expect("parses")).expect("lowers")
}

fn agrees_both_ways(checked: &wf::Checked, c: &Compiled, start: &[u32]) {
    let end = run(checked, Dir::Forward, 256, 256, start).unwrap_or_else(|e| panic!("{e}"));
    let fwd = c.run(c.load(start, EmuDir::Forward), 1_000_000);
    assert_eq!(fwd, Outcome::Done(end.clone()), "forward from {start:x?}");
    let back = run(checked, Dir::Backward, 256, 256, &end);
    assert_eq!(back.as_deref(), Ok(start), "R-MIR back");
    let bwd = c.run(c.load(&end, EmuDir::Backward), 1_000_000);
    assert_eq!(bwd, Outcome::Done(start.to_vec()), "backward from {end:x?}");
}

fn assert_bijection(l: Layout) {
    let n = l.vars();
    let mut regs = BTreeSet::new();
    let mut words = BTreeSet::new();
    let mut prev_reg = 0u32;
    let mut prev_word = l.msize();
    for i in 0..n {
        match l.home(i) {
            Home::Reg(r) => {
                assert!(
                    r.bits() > prev_reg,
                    "resident registers not ascending at {i}"
                );
                prev_reg = r.bits();
                assert!(regs.insert(r.bits()), "duplicate reg {r}");
            }
            Home::Word(a) => {
                assert!(a > prev_word, "frame words not ascending at {i}");
                prev_word = a;
                assert!(words.insert(a), "duplicate word {a}");
            }
        }
    }
    if !l.is_spilled() {
        assert_eq!(regs.len(), n);
        assert!(words.is_empty());
    } else {
        let resident = n.min(MAX_RESIDENT);
        assert_eq!(regs.len(), resident);
        assert_eq!(words.len(), n - resident);
        assert_eq!(
            regs.iter().copied().collect::<Vec<_>>(),
            (1..=resident as u32).collect::<Vec<_>>()
        );
        assert_eq!(
            words.iter().copied().collect::<Vec<_>>(),
            ((l.msize() + 1)..=(l.msize() + (n - resident) as u32)).collect::<Vec<_>>()
        );
    }
}

/// Non-spilling programs and spilled programs with `nvars <= MAX_RESIDENT`
/// preserve the exact identity mapping `i -> Home::Reg(i + 1)`.
#[test]
fn non_spilling_and_small_spilled_preserve_identity_layout() {
    // Registers-only (20 variables, hot loop on high index v19)
    let vars: Vec<String> = (0..20).map(|i| format!("v{i}")).collect();
    let src = format!(
        "{}\nprocedure main\n  from v19 == 0 do v19 += 1; v18 ^= v19 loop skip until v19 == 4\n",
        vars.join(" ")
    );
    let m = module(&src);
    let c = compile(&wf::check(&m).expect("checked")).expect("compiles");
    assert!(!c.layout.is_spilled());
    assert_bijection(c.layout);
    for i in 0..20 {
        assert_eq!(
            c.layout.home(i),
            Home::Reg(recant_emu::isa::Reg::from_bits(i as u32 + 1))
        );
    }

    // Spilled due to deep expression temporaries, but `nvars == 20 <= MAX_RESIDENT`:
    // still preserves exact identity layout.
    let mut e = "v18".to_string();
    for k in 0..12 {
        e = format!("(({e} ^ v19) + (v17 & {k}))");
    }
    let src_deep = format!(
        "{}\nprocedure main\n  from v19 == 0 do v19 += 1; v16 ^= {e} loop skip until v19 == 3\n",
        vars.join(" ")
    );
    let m2 = module(&src_deep);
    let c2 = compile(&wf::check(&m2).expect("checked")).expect("compiles");
    assert!(c2.layout.is_spilled());
    assert_bijection(c2.layout);
    assert_eq!(
        c2.layout,
        Layout::spilled(20, c2.layout.temp_slots()).expect("fits")
    );
    for i in 0..20 {
        assert_eq!(
            c2.layout.home(i),
            Home::Reg(recant_emu::isa::Reg::from_bits(i as u32 + 1))
        );
    }
}

/// High-index variables used inside a hot loop are promoted to resident
/// registers while cold low-index variables live in the spill frame, with
/// zero `EXCH` spills inside the loop and exact forward/backward agreement.
#[test]
fn loop_hot_high_index_vars_become_resident_and_run_both_ways() {
    let vars: Vec<String> = (0..40).map(|i| format!("v{i}")).collect();
    // v0..v19 are cold I/O copied once before/after the loop;
    // v23..v39 (17 vars: 16 state + counter v39) are hot inside a 10-iter loop.
    let mut pre = Vec::new();
    for i in 0..16 {
        pre.push(format!("v{} ^= v{i}", 23 + i));
    }
    let mut body = Vec::new();
    body.push("v39 += 1".to_string());
    for i in 0..16 {
        let a = 23 + i;
        let b = 23 + ((i + 1) % 16);
        body.push(format!("v{a} += v{b}"));
        body.push(format!("v{a} rotl= 7"));
    }
    let mut post = Vec::new();
    for i in 0..16 {
        post.push(format!("v{} ^= v{}", i + 4, 23 + i));
    }
    let src = format!(
        "{}\nprocedure main\n  {};\n  from v39 == 0 do {} loop skip until v39 == 10;\n  v39 -= 10;\n  {}\n",
        vars.join(" "),
        pre.join("; "),
        body.join("; "),
        post.join("; "),
    );
    let m = module(&src);
    let checked = wf::check(&m).expect("checked");
    let c = compile(&checked).expect("compiles");
    assert!(c.layout.is_spilled());
    assert_bijection(c.layout);

    let w = weights(&m);
    for (i, &weight) in w.iter().enumerate().take(40).skip(23) {
        assert!(
            matches!(c.layout.home(i), Home::Reg(_)),
            "hot loop var v{i} (weight {weight}) should be resident, got {:?}",
            c.layout.home(i)
        );
    }
    // Cold variables that didn't make the top 21 live in the frame.
    let spilled_cold = (0..23)
        .filter(|&i| matches!(c.layout.home(i), Home::Word(_)))
        .count();
    assert_eq!(spilled_cold, 40 - MAX_RESIDENT);

    // Loop body block (block 1) must have ZERO spill EXCH instructions.
    let b1 = c.blocks.iter().find(|b| b.block == 1).expect("loop block");
    let b1_text_start = c.asm.find("main_b1:").expect("main_b1 label");
    let b2_text_start = c.asm.find("main_b2:").expect("main_b2 label");
    let loop_asm = &c.asm[b1_text_start..b2_text_start];
    assert!(
        !loop_asm.contains("EXCH"),
        "hot loop (block {}, {} insns) should have zero EXCH spills:\n{loop_asm}",
        b1.block,
        b1.len
    );

    let mut start: Vec<u32> = (0..40)
        .map(|i| 0x1020_3040u32.wrapping_mul(i + 1))
        .collect();
    start[39] = 0;
    agrees_both_ways(&checked, &c, &start);
}

/// Nested loop depth (`16^2`) and inter-procedural call-site weighting
/// rank depth-2 callees strictly above depth-1 loops and top-level code.
#[test]
fn nested_loop_and_interprocedural_weights_rank_inner_callee_highest() {
    let vars: Vec<String> = (0..32).map(|i| format!("v{i}")).collect();
    // v0..v15 touched in depth-1 loop; v20..v31 touched in `inner` called
    // inside a depth-2 nested loop.
    let outer_ops: Vec<String> = (0..16).map(|i| format!("v{i} += 1")).collect();
    let inner_ops: Vec<String> = (20..32).map(|i| format!("v{i} ^= 3")).collect();
    let src = format!(
        "{}\nprocedure inner\n  {}\nprocedure main\n  from v18 == 0 do\n    v18 += 1;\n    {};\n    from v19 == 0 do\n      v19 += 1;\n      call inner\n    loop skip until v19 == 2;\n    v19 -= 2\n  loop skip until v18 == 2;\n  v18 -= 2\n",
        vars.join(" "),
        inner_ops.join("; "),
        outer_ops.join("; "),
    );
    let m = module(&src);
    let checked = wf::check(&m).expect("checked");
    let c = compile(&checked).expect("compiles");
    assert!(c.layout.is_spilled());
    assert_bijection(c.layout);

    // All 12 depth-2 callee vars (v20..v31) + both loop counters (v18, v19) must be resident.
    for i in [18, 19].into_iter().chain(20..32) {
        assert!(
            matches!(c.layout.home(i), Home::Reg(_)),
            "v{i} should be resident, got {:?}",
            c.layout.home(i)
        );
    }

    let mut start: Vec<u32> = (0..32).map(|i| i * 17 + 5).collect();
    start[18] = 0;
    start[19] = 0;
    agrees_both_ways(&checked, &c, &start);
}

/// `park`/`wake` targets are prioritized into resident registers ahead of
/// hotter unparked loop variables; exceeding `MAX_RESIDENT` parked variables
/// is still refused.
#[test]
fn park_wake_priority_promotes_cold_parked_var_into_register() {
    let vars: Vec<String> = (0..30).map(|i| format!("v{i}")).collect();
    let hot: Vec<String> = (0..21).map(|i| format!("v{i} += 1")).collect();
    let src = format!(
        "{}\nprocedure main\n  park v29;\n  from v22 == 0 do v22 += 1; {} loop skip until v22 == 3;\n  v22 -= 3;\n  wake v29\n",
        vars.join(" "),
        hot.join("; "),
    );
    let m = module(&src);
    let checked = wf::check(&m).expect("checked");
    let c = compile(&checked).expect("v29 should be promoted to a register");
    assert!(c.layout.is_spilled());
    assert_bijection(c.layout);
    assert!(matches!(c.layout.home(29), Home::Reg(_)));
    let mut start: Vec<u32> = (0..30).map(|i| i + 10).collect();
    start[22] = 0;
    agrees_both_ways(&checked, &c, &start);

    // 22 distinct parked variables cannot all fit in MAX_RESIDENT (21) registers.
    let parks: Vec<String> = (0..22).map(|i| format!("park v{i}")).collect();
    let too_many = format!(
        "{}\nprocedure main\n  {}\n",
        vars.join(" "),
        parks.join("; ")
    );
    let m2 = module(&too_many);
    let err = compile(&wf::check(&m2).expect("checked")).unwrap_err();
    assert!(matches!(err, Error::Unsupported { .. }), "{err:?}");
}

/// Spilled `Mode::Keep` (temporary slots in the frame) with non-identity
/// reordered homes: high-index resident vars and low-index spilled vars in
/// the same deep expression run identically forward and backward.
#[test]
fn spilled_mode_keep_with_reordered_homes_runs_both_ways() {
    let vars: Vec<String> = (0..35).map(|i| format!("v{i}")).collect();
    // Promote v14..v34 (21 vars) to registers via a loop; v0..v13 live in frame.
    let hot: Vec<String> = (15..35).map(|i| format!("v{i} += 1")).collect();
    let mut deep = "v0".to_string();
    for k in 0..16 {
        deep = format!("(({deep} ^ v34) + ((v1 & v33) ^ {k}))");
    }
    let src = format!(
        "{}\nprocedure main\n  from v14 == 0 do v14 += 1; {} loop skip until v14 == 2;\n  v14 -= 2;\n  v2 ^= {deep};\n  v32 ^= {deep}\n",
        vars.join(" "),
        hot.join("; "),
    );
    let m = module(&src);
    let checked = wf::check(&m).expect("checked");
    let c = compile(&checked).expect("compiles");
    assert!(c.layout.is_spilled());
    assert!(c.layout.temp_slots() > 0, "expected Mode::Keep temp slots");
    assert!(c.asm.contains("temporary slots"));
    assert_bijection(c.layout);
    // Low-index v0, v1, v2 are spilled; high-index v32, v33, v34 are resident.
    assert!(matches!(c.layout.home(0), Home::Word(_)));
    assert!(matches!(c.layout.home(2), Home::Word(_)));
    assert!(matches!(c.layout.home(32), Home::Reg(_)));
    assert!(matches!(c.layout.home(34), Home::Reg(_)));

    let mut start: Vec<u32> = (0..35)
        .map(|i| 0x9e37_79b9u32.wrapping_mul(i + 1))
        .collect();
    start[14] = 0;
    agrees_both_ways(&checked, &c, &start);
}
