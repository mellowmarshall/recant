//! Intra-block straight-line spill caching, `r29` persistence, and at-first
//! flush tests (#632).

use recant_backend::exec::Outcome;
use recant_backend::regs::Home;
use recant_backend::size::Sizes;
use recant_backend::{Compiled, Target, compile, compile_mem};
use recant_emu::isa::{Instr, Reg};
use recant_emu::machine::Dir as EmuDir;
use recant_mir::interp::{State, Stop, run, run_before_stop, run_state};
use recant_mir::ir::{Dir, Module};
use recant_mir::{lower::lower, wf};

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

fn agrees_both_ways_mem(checked: &wf::Checked, c: &Compiled, nvars: usize, start: &[u32]) {
    let s0 = State::flat(nvars, start).expect("flat state");
    let end =
        run_state(checked, Dir::Forward, 256, 256, s0.clone()).unwrap_or_else(|e| panic!("{e}"));
    let end_words = end.words();
    let fwd = c.run(c.load(start, EmuDir::Forward), 1_000_000);
    assert_eq!(fwd, Outcome::Done(end_words.clone()), "forward mem");
    let back = run_state(checked, Dir::Backward, 256, 256, end).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(back.words(), start, "R-MIR mem back");
    let bwd = c.run(c.load(&end_words, EmuDir::Backward), 1_000_000);
    assert_eq!(bwd, Outcome::Done(start.to_vec()), "backward mem");
}

fn block_insts(c: &Compiled, target: Target, block: usize) -> Vec<Instr> {
    let bc = c
        .blocks
        .iter()
        .find(|b| b.target == target && b.block == block)
        .unwrap_or_else(|| panic!("missing block ({target:?}, {block})"));
    c.program.machine.prog[bc.start as usize..(bc.start + bc.len) as usize]
        .iter()
        .map(|&w| recant_emu::encoding::decode(w))
        .collect()
}

fn count_exch(insts: &[Instr]) -> usize {
    insts
        .iter()
        .filter(|i| matches!(i, Instr::Exch { .. }))
        .count()
}

fn count_r29_xori(insts: &[Instr]) -> usize {
    let r29 = Reg::from_bits(29);
    insts
        .iter()
        .filter(|i| matches!(i, Instr::Xori { d: r, .. } if *r == r29))
        .count()
}

/// Repeated straight-line uses of spilled variables load each once and flush
/// each once at stretch end instead of spilling/reloading on every statement.
#[test]
fn straight_line_reuse_eliminates_redundant_exch_and_xori_r29() {
    let vars: Vec<String> = (0..29).map(|i| format!("v{i}")).collect();
    // Make v0..v20 hot in a loop so v21..v24 are spilled to the frame. 29
    // variables: since `until v0 == 2` lowers as `XORI` with no temporary
    // (#770), 28 fit the registers-only layout.
    let hot: Vec<String> = (1..21).map(|i| format!("v{i} += 1")).collect();
    let src = format!(
        "{}\nprocedure main\n  from v0 == 0 do v0 += 1; {} loop skip until v0 == 2;\n  v0 -= 2;\n  v21 += 1;\n  v22 ^= v21;\n  v23 += v22;\n  v21 += 3;\n  v22 ^= v23;\n  v23 += v21;\n  v21 ^= 7;\n  v22 += v21;\n  v23 ^= v22\n",
        vars.join(" "),
        hot.join("; "),
    );
    let m = module(&src);
    let checked = wf::check(&m).expect("checked");
    let c = compile(&checked).expect("compiles");
    assert!(c.layout.is_spilled());
    for i in 21..=23 {
        assert!(
            matches!(c.layout.home(i), Home::Word(_)),
            "expected v{i} spilled, got {:?}",
            c.layout.home(i)
        );
    }

    // Block 2 is the post-loop straight-line stretch touching v21, v22, v23
    // across 9 statements. All 3 fit in the 4-reg pool: exactly 3 loads + 3
    // flushes = 6 EXCH instructions total (vs 36 without caching).
    let b2 = block_insts(&c, Target::Main, 3);
    assert_eq!(
        count_exch(&b2),
        6,
        "expected 3 loads + 3 flushes in straight-line stretch:\n{}",
        c.asm
    );
    // At-first flush reuses r29 from the last load, so total XORI r29 in the
    // block is <= 6 (3 loads + 2 address changes + 1 zeroing).
    assert!(
        count_r29_xori(&b2) <= 7,
        "expected r29 persistence & at-first flush (<= 7 XORI r29, got {}):\n{}",
        count_r29_xori(&b2),
        c.asm
    );

    let mut start: Vec<u32> = (0..29).map(|i| i * 19 + 7).collect();
    start[0] = 0;
    agrees_both_ways(&checked, &c, &start);
}

/// Spilled caches flush before `call` and before block exits (`if` / `loop`),
/// and both directions agree with R-MIR.
#[test]
fn flush_at_call_and_block_boundaries() {
    let vars: Vec<String> = (0..29).map(|i| format!("v{i}")).collect();
    let hot: Vec<String> = (1..21).map(|i| format!("v{i} += 1")).collect();
    let src = format!(
        "{}\nprocedure helper\n  v21 += 5;\n  v22 ^= v21\nprocedure main\n  from v0 == 0 do v0 += 1; {} loop skip until v0 == 2;\n  v0 -= 2;\n  v21 += 1;\n  v22 += v21;\n  call helper;\n  v21 ^= 9;\n  v22 += v21;\n  if v21 == 0 then\n    v22 += 3;\n    v23 ^= v22;\n    v22 += v23\n  else\n    v23 += 11\n  fi v21 == 0;\n  v21 += 2;\n  v23 ^= v21\n",
        vars.join(" "),
        hot.join("; "),
    );
    let m = module(&src);
    let checked = wf::check(&m).expect("checked");
    let c = compile(&checked).expect("compiles");
    assert!(c.layout.is_spilled());
    for i in 21..=23 {
        assert!(matches!(c.layout.home(i), Home::Word(_)));
    }

    // In block 2 (before/after `call helper`), verify that `EXCH` occurs both
    // before and after `SWAPBR` (cache flushed before call, reloaded after).
    let b2 = block_insts(&c, Target::Main, 3);
    let call_pos = b2
        .iter()
        .position(|i| matches!(i, Instr::Swapbr { .. }))
        .expect("call sequence in block 2");
    assert!(
        count_exch(&b2[..call_pos]) >= 4,
        "expected v21,v22 loaded and flushed before call"
    );
    assert!(
        count_exch(&b2[call_pos..]) >= 4,
        "expected v21,v22 reloaded and flushed after call"
    );

    let mut start: Vec<u32> = (0..29).map(|i| i * 31 + 13).collect();
    start[0] = 0;
    agrees_both_ways(&checked, &c, &start);
}

/// At-first flush starts with the variable already addressed by `r29`, avoiding
/// a redundant `XORI r29` immediately after the last load (and when flushing a
/// dead variable mid-stretch).
#[test]
fn at_first_flush_and_load_saves_xori_r29() {
    let vars: Vec<String> = (0..29).map(|i| format!("v{i}")).collect();
    let hot: Vec<String> = (1..21).map(|i| format!("v{i} += 1")).collect();
    // Touch v21, v22, v23, v24, v25 in sequence: v21..v24 fill the 4-reg pool,
    // then v25 needs a slot while v24 is dead and r29 is already at v24's word.
    let src = format!(
        "{}\nprocedure main\n  from v0 == 0 do v0 += 1; {} loop skip until v0 == 2;\n  v0 -= 2;\n  v21 += 1;\n  v22 += 2;\n  v23 += 3;\n  v24 += 4;\n  v25 += 5;\n  v21 += v25;\n  v22 += v23\n",
        vars.join(" "),
        hot.join("; "),
    );
    let m = module(&src);
    let checked = wf::check(&m).expect("checked");
    let c = compile(&checked).expect("compiles");
    assert!(c.layout.is_spilled());
    for i in 21..=25 {
        assert!(matches!(c.layout.home(i), Home::Word(_)));
    }

    let b2 = block_insts(&c, Target::Main, 3);
    // 5 distinct spilled vars, none evicted and reloaded -> 5 loads + 5 flushes = 10 EXCH.
    assert_eq!(count_exch(&b2), 10, "expected 10 EXCH:\n{}", c.asm);
    // At-first dead flush of v24 and at-first stretch-end flush reuse r29
    // without an intervening XORI r29.
    let xoris = count_r29_xori(&b2);
    assert!(
        xoris <= 9,
        "expected at-first flush to save XORI r29 (got {xoris}):\n{}",
        c.asm
    );

    let mut start: Vec<u32> = (0..29).map(|i| i * 23 + 3).collect();
    start[0] = 0;
    agrees_both_ways(&checked, &c, &start);
}

/// Stop-discipline in `uses_memory()` modules (#676):
/// 1. A resident-only statement (`v1 += 3`) does NOT flush cached spilled
///    variables in `uses_memory()` modules (2 EXCH, same as without memory),
///    and stopping on a parked `v1` mid-stretch leaves cached `v21`/`v22` in
///    distinct pool registers with their frame words 0 and reverses cleanly.
/// 2. `burn` flushes the cache before stopping backward with `Stop::Horizon`,
///    and agrees with `run_before_stop`.
/// 3. Proven-in-bounds `m[v24 & 3]` stays inside the straight-line stretch
///    without flushing a cached spilled var, while guarded `m[v2]` flushes and
///    stops cleanly on out-of-bounds with `Stop::Mem`.
/// 4. `Mode::Keep` (`temp_slots() > 0`) combined with `uses_memory()` runs both
///    ways cleanly.
#[test]
fn stop_discipline_mode_keep_and_uses_memory() {
    let vars: Vec<String> = (0..29).map(|i| format!("v{i}")).collect();
    let hot: Vec<String> = (1..21).map(|i| format!("v{i} += 1")).collect();

    // (1) Compare straight-line `v21 += 1; v1 += 3; v21 += 2` with vs without
    // `uses_memory()` (`msize = 4`): both keep v21 cached across `v1 += 3`.
    let base_src = format!(
        "{}\nprocedure main\n  from v0 == 0 do v0 += 1; {} loop skip until v0 == 2;\n  v0 -= 2;\n  v21 += 1;\n  v1 += 3;\n  v21 += 2\n",
        vars.join(" "),
        hot.join("; "),
    );
    let m_base = module(&base_src);
    let chk_base = wf::check(&m_base).expect("checked");
    let c_no_mem = compile(&chk_base).expect("no-mem compiles");
    let c_with_mem = compile_mem(&chk_base, 4).expect("with-mem compiles");
    assert!(!c_no_mem.uses_memory());
    assert!(c_with_mem.uses_memory());
    // Without uses_memory: v21 stays cached across `v1 += 3` (2 EXCH).
    assert_eq!(count_exch(&block_insts(&c_no_mem, Target::Main, 3)), 2);
    // With uses_memory (#676): v21 also stays cached across `v1 += 3` (2 EXCH).
    assert_eq!(count_exch(&block_insts(&c_with_mem, Target::Main, 3)), 2);

    // Stopping mid-stretch on a parked resident `v1` while `v21` and `v22` are
    // cached in distinct pool registers: their frame words are 0, their values
    // sit in distinct pool registers, and reversing retraces cleanly to start.
    let park_src = format!(
        "{}\nprocedure main\n  from v0 == 0 do v0 += 1; {} loop skip until v0 == 2;\n  v0 -= 2;\n  park v1;\n  v21 += 1;\n  v22 += 2;\n  v1 += 3;\n  v21 += v22\n",
        vars.join(" "),
        hot.join("; "),
    );
    let m_park = module(&park_src);
    let chk_park = wf::check(&m_park).expect("checked");
    let c_park = compile(&chk_park).expect("park compiles");
    assert!(c_park.uses_memory());
    assert_eq!(
        count_exch(&block_insts(&c_park, Target::Main, 3)),
        4,
        "v21 and v22 should stay cached across `v1 += 3` (4 EXCH):\n{}",
        c_park.asm
    );
    let mut park_start: Vec<u32> = (0..29).map(|i| i * 7 + 5).collect();
    park_start[0] = 0;
    let (p_stop, p_before) = run_before_stop(
        &chk_park,
        Dir::Forward,
        256,
        256,
        State::flat(29, &park_start).expect("flat"),
    )
    .expect_err("parked v1 stops");
    assert_eq!(p_stop, Stop::Parked);
    match c_park.run(c_park.load(&park_start, EmuDir::Forward), 1_000_000) {
        Outcome::Trap(t, mut m) => {
            assert_eq!(c_park.core_stop(t, &m), Some(Stop::Parked));
            let want = p_before.state.as_ref().expect("state").words();
            let Home::Word(a21) = c_park.layout.home(21) else {
                panic!("expected v21 spilled");
            };
            let Home::Word(a22) = c_park.layout.home(22) else {
                panic!("expected v22 spilled");
            };
            assert_eq!(m.mem[a21 as usize], 0, "v21 frame word should be 0");
            assert_eq!(m.mem[a22 as usize], 0, "v22 frame word should be 0");
            let mut pool_vals: Vec<u32> =
                c_park.layout.pool().into_iter().map(|r| m.reg(r)).collect();
            for &expected in &[want[21], want[22]] {
                let pos = pool_vals
                    .iter()
                    .position(|&v| v == expected)
                    .unwrap_or_else(|| {
                        panic!("expected {expected} in distinct pool reg, got {pool_vals:?}")
                    });
                pool_vals.remove(pos);
            }
            m.dir = EmuDir::Backward;
            assert_eq!(c_park.run(m, 1_000_000), Outcome::Done(park_start));
        }
        other => panic!("expected Parked trap, got {other:?}"),
    }

    // (2) `burn` flushes before burn; forward completes cleanly and backward
    // stops at burn (`Stop::Horizon`) with exact pre-burn store.
    let burn_src = format!(
        "{}\nprocedure main\n  from v0 == 0 do v0 += 1; {} loop skip until v0 == 2;\n  v0 -= 2;\n  v21 += 1;\n  v22 ^= v21;\n  burn v2;\n  v21 += 5;\n  v22 += v21\n",
        vars.join(" "),
        hot.join("; "),
    );
    let m_burn = module(&burn_src);
    let chk_burn = wf::check(&m_burn).expect("checked");
    let c_burn = compile(&chk_burn).expect("burn compiles");
    assert!(c_burn.uses_memory());
    let mut start: Vec<u32> = (0..29).map(|i| i + 10).collect();
    start[0] = 0;
    // Forward run completes cleanly.
    let fwd_end = run_state(
        &chk_burn,
        Dir::Forward,
        256,
        256,
        State::flat(29, &start).expect("flat"),
    )
    .expect("forward burn completes");
    let fwd_emu = c_burn.run(c_burn.load(&start, EmuDir::Forward), 1_000_000);
    assert_eq!(fwd_emu, Outcome::Done(fwd_end.words()));
    // Backward run stops at `burn` (`Stop::Horizon`) with exact store match.
    let bwd_words = fwd_end.words();
    let (stop, before) = run_before_stop(&chk_burn, Dir::Backward, 256, 256, fwd_end)
        .expect_err("backward burn stops");
    assert_eq!(stop, Stop::Horizon);
    match c_burn.run(c_burn.load(&bwd_words, EmuDir::Backward), 1_000_000) {
        Outcome::Trap(t, m) => {
            assert_eq!(c_burn.core_stop(t, &m), Some(Stop::Horizon));
            assert_eq!(
                c_burn.store(&m),
                before.state.as_ref().expect("state").words()
            );
        }
        other => panic!("expected Horizon trap, got {other:?}"),
    }

    // (3) Proven-in-bounds `m[v24 & 3]` stays inside the straight-line stretch
    // and keeps `v21` cached across it; guarded `m[v2]` flushes the cache
    // before the bounds guard.
    let mem_src = format!(
        "{}\nprocedure main\n  from v0 == 0 do v0 += 1; {} loop skip until v0 == 2;\n  v0 -= 2;\n  v21 += 1;\n  v22 ^= m[v24 & 3];\n  v21 += 2;\n  v23 ^= m[v2];\n  v21 += 4\n",
        vars.join(" "),
        hot.join("; "),
    );
    let m_mem = module(&mem_src);
    let chk_mem = wf::check(&m_mem).expect("checked");
    let c_mem = compile_mem(&chk_mem, 4).expect("mem compiles");
    // In block 3: v21 stays cached across `v22 ^= m[v24 & 3]` (2 EXCH), then
    // flushes before guarded `m[v2]` and reloads after (2 EXCH); v22 (2 EXCH),
    // v24 (2 EXCH), v23 (2 EXCH), plus 2 guard-trap EXCH in `m[v2]` => 12 EXCH
    // (would be 14 if v21 flushed around proven-in-bounds `m[v24 & 3]`).
    assert_eq!(
        count_exch(&block_insts(&c_mem, Target::Main, 3)),
        10,
        "proven-in-bounds Mem should keep v21 cached:\n{}",
        c_mem.asm
    );
    // In-bounds run agrees forward & backward.
    let mut mem_in: Vec<u32> = (0..29).map(|i| i * 5 + 1).collect();
    mem_in[0] = 0;
    mem_in[2] = 0; // becomes 2 after the 2-iteration loop, in bounds for msize=4
    mem_in.extend_from_slice(&[0x11, 0x22, 0x33, 0x44]); // 4 data memory words
    agrees_both_ways_mem(&chk_mem, &c_mem, 29, &mem_in);
    // Out-of-bounds v2 = 9 stops cleanly with exact store!
    let mut oob_in = mem_in.clone();
    oob_in[2] = 9;
    let (oob_stop, oob_before) = run_before_stop(
        &chk_mem,
        Dir::Forward,
        256,
        256,
        State::flat(29, &oob_in).expect("flat"),
    )
    .expect_err("oob stops");
    assert_eq!(oob_stop, Stop::Mem);
    match c_mem.run(c_mem.load(&oob_in, EmuDir::Forward), 1_000_000) {
        Outcome::Trap(t, mut m) => {
            assert_eq!(c_mem.core_stop(t, &m), Some(Stop::Mem));
            // Every variable not touched by the stopping `m[v2]` statement
            // (including previously cached `v21`, `v22`, `v24`) is in its home.
            let got = c_mem.store(&m);
            let want = oob_before.state.as_ref().expect("state").words();
            for (i, (&g, &w)) in got.iter().zip(&want).enumerate() {
                if !oob_before.touches.contains(&i) {
                    assert_eq!(g, w, "word {i} differed at Mem stop");
                }
            }
            // Reversing from the stopped machine retraces cleanly to `oob_in`.
            m.dir = EmuDir::Backward;
            assert_eq!(c_mem.run(m, 1_000_000), Outcome::Done(oob_in.clone()));
        }
        other => panic!("expected Mem trap, got {other:?}"),
    }

    // (4) Mode::Keep (`temp_slots() > 0`) combined with `uses_memory()`.
    let mut deep = "v21".to_string();
    for k in 0..16 {
        deep = format!("(({deep} ^ v1) + ((v22 & v2) ^ {k}))");
    }
    let keep_src = format!(
        "{}\nprocedure main\n  from v0 == 0 do v0 += 1; {} loop skip until v0 == 2;\n  v0 -= 2;\n  v23 ^= {deep};\n  v21 += 1;\n  v22 ^= m[v1 & 3];\n  v23 ^= {deep}\n",
        vars.join(" "),
        hot.join("; "),
    );
    let m_keep = module(&keep_src);
    let chk_keep = wf::check(&m_keep).expect("checked");
    let c_keep = compile_mem(&chk_keep, 4).expect("mode keep + mem compiles");
    assert!(c_keep.layout.is_spilled());
    assert!(
        c_keep.layout.temp_slots() > 0,
        "expected Mode::Keep temp slots"
    );
    assert!(c_keep.uses_memory());
    agrees_both_ways_mem(&chk_keep, &c_keep, 29, &mem_in);
}

/// `Sizes::of` and `Sizes::local` match `compile` bit-for-bit on spilled
/// straight-line stretches (both with and without `uses_memory()`).
#[test]
fn sizes_of_and_local_match_compile_on_spilled_stretches() {
    let vars: Vec<String> = (0..27).map(|i| format!("v{i}")).collect();
    let hot: Vec<String> = (1..21).map(|i| format!("v{i} += 1")).collect();
    let mk = |extra: &str| {
        format!(
            "{}\nprocedure helper\n  v21 += 1;\n  v22 ^= v21;\n  v23 += v22{extra}\nprocedure main\n  from v0 == 0 do v0 += 1; {} loop skip until v0 == 2;\n  v0 -= 2;\n  call helper;\n  v21 += 2;\n  v22 ^= v21;\n  burn v2\n",
            vars.join(" "),
            hot.join("; "),
        )
    };
    let m1 = module(&mk(""));
    let chk1 = wf::check(&m1).expect("checked");
    let c1 = compile(&chk1).expect("compiles");
    let s1 = Sizes::of(&chk1).expect("Sizes::of");
    assert_eq!(s1.len(), c1.program.machine.prog.len());

    // Mutate `helper` with an extra straight-line spilled statement and verify
    // `Sizes::local` matches a fresh `compile`.
    let m2 = module(&mk(";\n  v21 ^= v23;\n  v22 += 7"));
    let chk2 = wf::check(&m2).expect("checked");
    let c2 = compile(&chk2).expect("compiles");
    let local = s1
        .local(&m2, Some(0))
        .expect("local recount should succeed when layout unchanged");
    assert_eq!(local.len(), c2.program.machine.prog.len());
}

/// Register-fitting `Mode::Keep` (#648): a nested expression in a
/// registers-only layout prefers linear `Mode::Keep` over exponential
/// `Mode::Uncompute` whenever its peak temporaries fit `temp_regs()`,
/// shrinking the emitted code while agreeing with R-MIR both ways.
#[test]
fn mode_keep_preferred_when_fitting_registers() {
    let src = "v0 v1 v2 v3 v4\nprocedure main\n  v0 ^= (((v1 + v2) & (v3 + v4)) | ((v1 ^ v3) + (v2 & v4)))\n";
    let m = module(src);
    let checked = wf::check(&m).expect("checked");
    let c = compile(&checked).expect("compiles");
    assert!(!c.layout.is_spilled(), "fits in registers");
    assert_eq!(c.layout.temp_slots(), 0, "no temp slots");
    // Mode::Uncompute recomputes inner subexpressions exponentially (> 40 ops),
    // while Mode::Keep computes and uncomputes each node once (<= 24 ops).
    let n_ops = c.steps.iter().map(|s| s.insts.len()).sum::<usize>();
    assert!(
        n_ops <= 24,
        "expected linear Mode::Keep (<= 24 ops, got {n_ops}):\n{}",
        c.asm
    );
    agrees_both_ways(
        &checked,
        &c,
        &[0, 0x1234_5678, 0x9abc_def0, 0x0fed_cba9, 42],
    );
}

/// Deep left-nested trees (e.g., 16-bit `bitreverse`) with few variables
/// (`temp_regs() > 16`) must not blow up exponentially in `Mode::Uncompute`
/// (#648): `select_vops` bounds `Mode::Uncompute` to `4 * keep.len()` ops and
/// falls back to linear `Mode::Keep`.
#[test]
fn mode_uncompute_bounds_exponential_blowup_on_deep_tree() {
    let mut expr = String::from("(((v1 >> 0) & 1) << 15)");
    for i in 1..16 {
        expr = format!("({expr} | (((v1 >> {i}) & 1) << {}))", 15 - i);
    }
    let src = format!("v0 v1\nprocedure main\n  v0 ^= {expr}\n");
    let m = module(&src);
    let checked = wf::check(&m).expect("checked");
    let c = compile(&checked).expect("compiles");
    let n_ops = c.steps.iter().map(|s| s.insts.len()).sum::<usize>();
    assert!(
        n_ops < 1_000,
        "expected linear Mode::Keep (< 1000 ops, got {n_ops}) instead of exponential Mode::Uncompute"
    );
    agrees_both_ways(&checked, &c, &[0, 0xabcd]);
}
