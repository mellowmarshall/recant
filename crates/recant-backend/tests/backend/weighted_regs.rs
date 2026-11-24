//! Loop-weighted resident register allocation tests (#624).

use recant_backend::exec::Outcome;
use recant_backend::regs::{
    Home, Layout, MAX_BASE, MAX_RESIDENT, MAX_SPILL_POOL, MAX_VARS, weights,
};
use recant_backend::{Compiled, Error, compile, compile_mem};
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
    let msize = c.layout.msize() as usize;
    let mut start_mem = start.to_vec();
    start_mem.resize(start.len() + msize, 0);
    let mut end_mem = end.clone();
    end_mem.resize(end.len() + msize, 0);
    let fwd = c.run(c.load(&start_mem, EmuDir::Forward), 1_000_000);
    assert_eq!(
        fwd,
        Outcome::Done(end_mem.clone()),
        "forward from {start:x?}"
    );
    let back = run(checked, Dir::Backward, 256, 256, &end);
    assert_eq!(back.as_deref(), Ok(start), "R-MIR back");
    let bwd = c.run(c.load(&end_mem, EmuDir::Backward), 1_000_000);
    assert_eq!(bwd, Outcome::Done(start_mem), "backward from {end:x?}");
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
        let resident = l.resident_vars();
        assert!(resident <= n.min(MAX_RESIDENT));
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

    // Loop body block (block 1) must have ZERO spill EXCH instructions. Its
    // text runs to the next block's label: the exit block `main_b3`, since
    // the `until v39 == 10` return part `main_b2` is deferred (#770).
    let b1 = c.blocks.iter().find(|b| b.block == 1).expect("loop block");
    let b1_text_start = c.asm.find("main_b1:").expect("main_b1 label");
    let next_start = c.asm.find("main_b3_h:").expect("main_b3 label");
    assert!(next_start > b1_text_start, "the exit follows the loop body");
    let loop_asm = &c.asm[b1_text_start..next_start];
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

fn rotating_straight_line_src(rounds: usize) -> String {
    let vars: Vec<String> = (0..40).map(|i| format!("v{i}")).collect();
    let mut stmts = Vec::with_capacity(rounds * 40);
    for _ in 0..rounds {
        for i in 0..40 {
            stmts.push(format!("v{i} += v{} ^ v{}", (i + 1) % 40, (i + 7) % 40));
        }
    }
    format!(
        "{}\nprocedure main\n  {}\n",
        vars.join(" "),
        stmts.join(";\n  ")
    )
}

/// Case B of [`spill_pressure_widens_straight_line_and_honors_frame_bounds`]
/// (#731): the rotating straight-line kernel, then a deep expression whose
/// temporaries are live while it reads `v17 & v18`, so the narrow layout
/// spills temporary slots and `frame(21)` is strictly smaller than the
/// narrow frame. Keeps v0..=v16 ranked #1..#17 and v17..=v20 ranked
/// #18..#21 (resident at k=21, spilled at a narrower k).
fn case_b_src() -> String {
    let mut left = "v0".to_string();
    for k in 0..12 {
        left = format!("(({left} ^ v1) + ((v2 & v4) ^ {k}))");
    }
    let deep = format!("({left} + (v17 & v18))");
    let bump: Vec<String> = (0..17).map(|i| format!("v{i} += 1")).collect();
    let mut src = rotating_straight_line_src(6);
    src.push_str(&format!(
        "; {}; {}; v3 ^= {deep}\n",
        bump.join("; "),
        bump.join("; ")
    ));
    src
}

/// Direct tests for `pressure::resident_count` (#731): straight-line kernels
/// widen the spill pool (<= MAX_SPILL_POOL), loop-heavy modules keep 21
/// residents, and tight `msize` / `MAX_VARS` bounds fall back cleanly instead
/// of failing to compile.
#[test]
fn spill_pressure_widens_straight_line_and_honors_frame_bounds() {
    let m = module(&rotating_straight_line_src(6));
    let checked = wf::check(&m).expect("checked");

    // 1. Unconstrained straight-line kernel widens the pool (< 21 residents).
    let wide = compile(&checked).expect("compiles");
    assert!(wide.layout.is_spilled());
    assert!(
        wide.layout.resident_vars() < MAX_RESIDENT,
        "expected < {MAX_RESIDENT} residents, got {}",
        wide.layout.resident_vars()
    );
    assert!(wide.layout.pool().len() <= MAX_SPILL_POOL as usize);
    assert_bijection(wide.layout);
    let start: Vec<u32> = (0..40).map(|i| i * 31 + 7).collect();
    agrees_both_ways(&checked, &wide, &start);

    // 2. Tight msize (reviewer's rot.rc --msize 32748): frame(21) = 19 fits
    // MAX_BASE (32767), whereas frame(17) = 23 would overflow. Must compile!
    let tight = compile_mem(&checked, 32_748).expect("msize 32748 must compile at 21 residents");
    assert_eq!(tight.layout.resident_vars(), MAX_RESIDENT);
    assert_eq!(tight.layout.frame(), 19);
    assert_eq!(tight.layout.msize() + tight.layout.frame(), MAX_BASE);
    assert_bijection(tight.layout);
    agrees_both_ways(&checked, &tight, &start);

    // One word looser allows k = 20 (frame = 20, pool = 7).
    let looser = compile_mem(&checked, 32_747).expect("msize 32747 compiles");
    assert!(looser.layout.resident_vars() >= 20);
    assert!(looser.layout.msize() + looser.layout.frame() <= MAX_BASE);

    // One word tighter still fails cleanly with TooMuchMemory.
    let err = compile_mem(&checked, 32_749).unwrap_err();
    assert_eq!(
        err,
        Error::TooMuchMemory {
            msize: 32_749,
            frame: 19,
        }
    );

    // 3. Loop-heavy module with 21 hot variables keeps all MAX_RESIDENT (21).
    let vars: Vec<String> = (0..32).map(|i| format!("v{i}")).collect();
    let hot: Vec<String> = (1..21).map(|i| format!("v{i} += 1")).collect();
    let loop_src = format!(
        "{}\nprocedure main\n  from v0 == 0 do v0 += 1; {} loop skip until v0 == 4;\n  v0 -= 4\n",
        vars.join(" "),
        hot.join("; "),
    );
    let lm = module(&loop_src);
    let lc = compile(&wf::check(&lm).expect("checked")).expect("compiles");
    assert_eq!(lc.layout.resident_vars(), MAX_RESIDENT);

    // 4. Case B: slots > 0 pushes the narrow-resident frame past MAX_BASE on
    // pass 2, so compile_mem falls back cleanly to MAX_RESIDENT (21). Keep
    // v0..=v16 ranked #1..#17 and v17..=v20 ranked #18..#21 (resident at k=21,
    // spilled at k=17), then touch v17..=v20 inside a deep expression so
    // frame(21) is strictly smaller than frame(17) even with temp slots.
    // Evaluate a deep `&` tree first (leaving its uncompute temps live), then
    // evaluate `(v17 & v18)` while those temps are live: at k=17 v17/v18 need
    // pool regs (spilling extra temp slots), while at k=21 both are resident,
    // making frame(21) strictly smaller than frame(17).
    let case_b_src = case_b_src();
    let bm = module(&case_b_src);
    let bchecked = wf::check(&bm).expect("checked");
    let bwide = compile(&bchecked).expect("case B compiles unconstrained");
    assert!(bwide.layout.resident_vars() < MAX_RESIDENT);
    let slots = bwide.layout.temp_slots();
    assert!(slots > 0, "expected temp slots > 0");
    // Choose msize so k=bwide fits at slots=0 and overflows on pass 2 (with
    // slots), while k=21 fits with its smaller frame.
    let narrow_frame = (40 - bwide.layout.resident_vars()) as u32 + slots;
    let msize_b = MAX_BASE - narrow_frame + 1;
    assert!(msize_b + (40 - bwide.layout.resident_vars()) as u32 <= MAX_BASE);
    let btight = compile_mem(&bchecked, msize_b).expect("case B fallback must compile");
    assert_eq!(btight.layout.resident_vars(), MAX_RESIDENT);
    assert!(btight.layout.msize() + btight.layout.frame() <= MAX_BASE);
    agrees_both_ways(&bchecked, &btight, &start);

    // 5. Straight-line module at MAX_VARS (no hot loop) still fits MAX_FRAME
    // because min_resident_for clamps k >= MAX_RESIDENT.
    let mut max_m = module(&rotating_straight_line_src(2));
    for i in max_m.vars.len()..MAX_VARS {
        max_m.vars.push(format!("x{i}"));
    }
    let lmax = Layout::spilled_for(&max_m, 0).expect("MAX_VARS straight-line must fit MAX_FRAME");
    assert_eq!(lmax.resident_vars(), MAX_RESIDENT);
    assert_eq!(lmax.frame(), recant_backend::regs::MAX_FRAME);
}

/// `Sizes::of`'s pass-2 fallback near [`MAX_VARS`] (#731 review, #737):
/// with `N` variables, `min_resident_for(N, 0)` lets the narrow resident
/// count of case B fit [`recant_backend::regs::MAX_FRAME`] at 0 temporary
/// slots, its slots then push the frame one word past it, and both
/// `compile` and `Sizes::of` fall back to [`MAX_RESIDENT`] residents and
/// agree on the program's length.
#[test]
fn sizes_of_falls_back_to_max_resident_near_max_vars_like_compile() {
    use recant_backend::regs::MAX_FRAME;
    use recant_backend::size::Sizes;
    let small = module(&case_b_src());
    let narrow = compile(&wf::check(&small).expect("checked")).expect("compiles");
    let (k, slots) = (narrow.layout.resident_vars(), narrow.layout.temp_slots());
    assert!(k < MAX_RESIDENT && slots > 0, "k {k}, slots {slots}");
    // N - k + slots = MAX_FRAME + 1, while N - k <= MAX_FRAME
    let n = MAX_FRAME as usize + k - slots as usize + 1;
    assert!(n <= MAX_VARS);
    // the extra variables are declared and never read
    let src = case_b_src();
    let (decl, body) = src.split_once('\n').expect("a declaration line");
    let extra: Vec<String> = (small.vars.len()..n).map(|i| format!("x{i}")).collect();
    let big = module(&format!("{decl} {}\n{body}", extra.join(" ")));
    assert_eq!(big.vars.len(), n);
    let first = Layout::spilled_for(&big, 0).expect("pass 1 fits at 0 slots");
    assert_eq!(first.resident_vars(), k, "pass 1 takes the narrow count");
    let checked = wf::check(&big).expect("checked");
    let c = compile(&checked).expect("the fallback compiles");
    assert_eq!(c.layout.resident_vars(), MAX_RESIDENT, "pass 2 fell back");
    assert!(c.layout.frame() <= MAX_FRAME);
    let sizes = Sizes::of(&checked).expect("Sizes::of falls back too");
    assert_eq!(sizes.len(), c.program.machine.prog.len());
}

/// A loop that runs once — its exit condition a nonzero literal, or (its
/// inverse) its top's entry assertion one, as in the lifter's
/// one-iteration mark (#743) — adds no loop depth: a statement in its body
/// weighs what one beside it weighs, while a loop that can come back still
/// weighs `16x`.
#[test]
fn single_trip_loops_add_no_depth_both_ways() {
    let hot = "from j == 0 do j += 1 loop skip until j == 3;\n  j -= 3";
    for once in [
        "from k == 0 do k += 1; b += 1 loop skip until 1",
        "from 1 do k -= 1; b += 1 loop skip until k == 0",
    ] {
        let src = format!("a b k j\nprocedure main\n  a += 1;\n  {once};\n  {hot}\n");
        let w = weights(&module(&src));
        let (a, b, k, j) = (w[0], w[1], w[2], w[3]);
        assert_eq!(b, a, "a once-run body weighs as the code beside it: {w:?}");
        assert_eq!(
            k, 3,
            "its counter: the entry assertion (2) and its update (1): {w:?}"
        );
        assert!(
            j >= 16 * 3,
            "a loop that comes back still weighs 16x: {w:?}"
        );
    }
}
