//! Integration tests for shared per-procedure bounds-guard lowering (Part of
//! #462), code-size telemetry, `compile_par` determinism, and `TraceDiff`
//! forward/reverse/OOB-trap parity.

use recant_backend::bounds_report::{
    BOUNDS_GUARD_SCHEMA_VERSION, compare_bounds_guard, verify_bounds_guard,
};
use recant_backend::exec::Outcome;
use recant_backend::metrics::collect_metrics;
use recant_backend::{
    BoundsGuardMode, CompileOptions, Compiled, compile_mem, compile_mem_with_options,
    compile_with_bounds_mode,
};
use recant_emu::machine::{Dir, Res, Trap};
use recant_emu::step::run_code_quiet;
use recant_emu::trace_diff::{TraceDiffConfig, diff_endpoints};
use recant_mir::interp::Stop;
use recant_mir::ir::Module;
use recant_mir::{lower, wf};

const ARRAY_REVERSE: &str = include_str!("../../../../spec/lang/examples/memory/array_reverse.rc");
const PARKED_BOUNDS: &str = include_str!("../../../../spec/lang/examples/memory/parked_bounds.rc");
const CRC32_TABLE: &str = include_str!("../../../recant-core-model/tests/programs/crc32_table.rc");

const MULTI_ACCESS_SRC: &str = "\
x y z w i j k

procedure mix
  x <=> m[i];
  y <=> m[j];
  z ^= m[i];
  w ^= m[k];
  x += y;
  z ^= w

procedure main
  call mix;
  x <=> m[j];
  y <=> m[k];
  z ^= m[i];
  w ^= m[j];
  uncall mix
";

fn parse_module(src: &str) -> Module {
    let parsed = recant_syntax::parse(src).expect("parse");
    lower::lower(&parsed).expect("lower")
}

fn store_with_mem(vars: &[u32], mem: impl IntoIterator<Item = u32>) -> Vec<u32> {
    vars.iter().copied().chain(mem).collect()
}

fn compile_pair(src: &str, msize: u32) -> (Compiled, Compiled) {
    let module = parse_module(src);
    let checked = wf::check(&module).expect("wf");
    let per = compile_mem(&checked, msize).expect("per_access");
    let sh =
        compile_with_bounds_mode(&checked, msize, BoundsGuardMode::SharedPerProc).expect("shared");
    (per, sh)
}

fn assert_json_clean(input: &str) {
    assert!(input.starts_with('{') && input.ends_with('}'), "{input}");
    assert!(!input.contains("NaN") && !input.contains("inf"), "{input}");
    let mut in_str = false;
    let mut esc = false;
    let mut depth = 0i32;
    for b in input.bytes() {
        if in_str {
            if esc {
                esc = false;
            } else if b == b'\\' {
                esc = true;
            } else if b == b'"' {
                in_str = false;
            } else {
                assert!(b >= 0x20, "unescaped ctrl byte {b} in {input}");
            }
        } else {
            match b {
                b'"' => in_str = true,
                b'{' | b'[' => depth += 1,
                b'}' | b']' => depth -= 1,
                _ => {}
            }
            assert!(depth >= 0, "unbalanced JSON in {input}");
        }
    }
    assert!(!in_str && depth == 0, "malformed JSON: {input}");
}

fn assert_trace_diff_parity(
    name: &str,
    per_access: &Compiled,
    shared: &Compiled,
    store: &[u32],
    limit: u64,
) {
    let m_base = per_access.load(store, Dir::Forward);
    let m_sh = shared.load(store, Dir::Forward);
    let cfg = TraceDiffConfig::default()
        .with_step_limit(limit)
        .with_reverse_roundtrip(true)
        .with_labels("per_access", "shared_per_proc");
    let diff = diff_endpoints(
        m_base,
        Some(per_access.program.code()),
        m_sh,
        Some(shared.program.code()),
        &cfg,
    );
    assert!(
        diff.equivalent,
        "{name}: endpoint parity failed: diffs={:?}, rt={:?}",
        diff.endpoint_diffs, diff.reverse_roundtrip
    );
    assert_json_clean(&diff.to_json());
}

#[test]
fn default_compile_mem_is_bit_identical_to_per_access() {
    for (src, msize) in [
        (MULTI_ACCESS_SRC, 10u32),
        (ARRAY_REVERSE, 6u32),
        (CRC32_TABLE, 768u32),
        (PARKED_BOUNDS, 5u32),
    ] {
        let module = parse_module(src);
        let checked = wf::check(&module).expect("wf");
        let default_c = compile_mem(&checked, msize).expect("default compile_mem");
        let opt_default =
            compile_mem_with_options(&checked, msize, CompileOptions::default()).expect("opts");
        let explicit_per =
            compile_with_bounds_mode(&checked, msize, BoundsGuardMode::PerAccess).expect("mode");

        assert_eq!(default_c.asm, opt_default.asm);
        assert_eq!(default_c.asm, explicit_per.asm);
        assert_eq!(
            default_c.program.machine.prog,
            opt_default.program.machine.prog
        );
        assert_eq!(
            default_c.program.machine.prog,
            explicit_per.program.machine.prog
        );
        assert_eq!(default_c.blocks, explicit_per.blocks);
        assert_eq!(default_c.stubs(), explicit_per.stubs());
    }
}

#[test]
fn shared_per_proc_shrinks_multi_access_and_preserves_forward_reverse_oob() {
    let module = parse_module(MULTI_ACCESS_SRC);
    let checked = wf::check(&module).expect("wf");
    let msize = 10u32;
    let per_access = compile_mem(&checked, msize).expect("per_access");
    let shared =
        compile_with_bounds_mode(&checked, msize, BoundsGuardMode::SharedPerProc).expect("shared");

    assert!(
        shared.program.machine.prog.len() < per_access.program.machine.prog.len(),
        "expected strict instruction reduction: shared={} vs per_access={}",
        shared.program.machine.prog.len(),
        per_access.program.machine.prog.len(),
    );
    assert!(shared.stubs().len() < per_access.stubs().len());
    assert!(shared.uses_memory());
    let metrics = collect_metrics(&shared);
    assert_eq!(
        metrics.total_instructions,
        shared.program.machine.prog.len()
    );

    let in_bounds = vec![
        store_with_mem(&[11, 22, 33, 44, 0, 3, 9], 100..110),
        store_with_mem(
            &[0x1234_5678, 0x9abc_def0, 0x55aa_55aa, 0x0f0f_0f0f, 2, 5, 8],
            1..=10,
        ),
    ];
    let oob = vec![
        store_with_mem(&[1, 2, 3, 4, 10, 0, 1], [0; 10]),
        store_with_mem(&[1, 2, 3, 4, 0, 11, 1], [0; 10]),
        store_with_mem(&[1, 2, 3, 4, 0, 1, u32::MAX], [0; 10]),
    ];

    for store in &in_bounds {
        assert_trace_diff_parity("multi_access_ok", &per_access, &shared, store, 100_000);
        let fwd_base = per_access.run(per_access.load(store, Dir::Forward), 100_000);
        let fwd_sh = shared.run(shared.load(store, Dir::Forward), 100_000);
        assert_eq!(fwd_base, fwd_sh);
        if let Outcome::Done(end_store) = fwd_sh {
            let bwd_sh = shared.run(shared.load(&end_store, Dir::Backward), 100_000);
            assert_eq!(bwd_sh, Outcome::Done(store.clone()));
        } else {
            panic!("expected Done, got {fwd_sh:?}");
        }
    }

    for store in &oob {
        let r_base = run_code_quiet(
            100_000,
            Res::Run(per_access.load(store, Dir::Forward)),
            per_access.program.code(),
        );
        let r_sh = run_code_quiet(
            100_000,
            Res::Run(shared.load(store, Dir::Forward)),
            shared.program.code(),
        );
        assert_eq!(r_base.trap(), Some(Trap::TMem));
        assert_eq!(r_sh.trap(), Some(Trap::TMem));
        assert_eq!(
            per_access.core_stop(Trap::TMem, r_base.machine()),
            Some(Stop::Mem)
        );
        assert_eq!(
            shared.core_stop(Trap::TMem, r_sh.machine()),
            Some(Stop::Mem)
        );
        let bwd_from_halt = shared.run(shared.load(store, Dir::Backward), 100_000);
        match bwd_from_halt {
            Outcome::Trap(Trap::TMem, m) => {
                assert_eq!(shared.core_stop(Trap::TMem, &m), Some(Stop::Mem));
            }
            other => panic!("expected backward TMem, got {other:?}"),
        }
    }

    let report =
        verify_bounds_guard(&checked, msize, &in_bounds, &oob, 100_000).expect("verify report");
    assert_eq!(report.schema_version, BOUNDS_GUARD_SCHEMA_VERSION);
    assert!(report.instructions_saved > 0);
    assert!(report.savings_pct > 0.0);
    assert!(report.shared_helper_count >= 2);
    assert!(report.shared_per_proc_stub_count < report.per_access_stub_count);
    let parity = report.parity.as_ref().expect("parity present");
    assert!(parity.all_passed, "details: {:?}", parity.details);
    assert!(parity.forward_parity);
    assert!(parity.reverse_roundtrip_parity);
    assert!(parity.oob_trap_parity);
    let json = report.to_json();
    assert_json_clean(&json);
    assert!(json.contains("\"schema_version\":\"1.0.0\""));
    println!("BOUNDS_GUARD_JSON={json}");
    assert!(
        report
            .to_markdown()
            .contains("# Shared Per-Procedure Bounds-Guard Report")
    );
    assert!(report.to_markdown().contains("Parity (PASS)"));
}

#[test]
fn shared_per_proc_real_kernels_parked_spilled_and_pow2_cases() {
    let arr_mod = parse_module(ARRAY_REVERSE);
    let arr_checked = wf::check(&arr_mod).expect("wf");
    let arr_report = verify_bounds_guard(
        &arr_checked,
        6,
        &[vec![0, 5, 0, 3, 10, 20, 30, 40, 50, 60]],
        &[vec![0, 6, 0, 3, 10, 20, 30, 40, 50, 60]],
        100_000,
    )
    .expect("array_reverse");
    assert!(arr_report.instructions_saved > 0);
    let arr_p = arr_report.parity.as_ref().expect("parity");
    assert!(
        arr_p.all_passed,
        "array_reverse parity: {:?}",
        arr_p.details
    );
    assert_json_clean(&arr_report.to_json());

    let crc_mod = parse_module(CRC32_TABLE);
    let crc_checked = wf::check(&crc_mod).expect("wf");
    let crc_report = compare_bounds_guard(&crc_checked, 768).expect("crc32 768");
    assert!(crc_report.instructions_saved > 0);
    assert!(crc_report.shared_helper_count >= 1);
    assert_json_clean(&crc_report.to_json());

    let park_multi = "\
x y a b flag
procedure main
  if flag == 1 then park x else skip fi flag == 1;
  x <=> m[a];
  y <=> m[b];
  x <=> m[b];
  if flag == 1 then wake x else skip fi flag == 1
";
    let (park_base, park_sh) = compile_pair(park_multi, 6);
    assert!(park_sh.program.machine.prog.len() < park_base.program.machine.prog.len());
    let parked_oob = vec![9, 8, 99, 100, 1, 1, 2, 3, 4, 5, 6];
    let r_base = park_base.run(park_base.load(&parked_oob, Dir::Forward), 10_000);
    let r_sh = park_sh.run(park_sh.load(&parked_oob, Dir::Forward), 10_000);
    assert!(matches!(r_base, Outcome::Trap(Trap::TPark, _)));
    assert!(matches!(r_sh, Outcome::Trap(Trap::TPark, _)));

    let pow2_same = "\
x a
procedure main
  x ^= m[a];
  x ^= m[a];
  x ^= m[a];
  x ^= m[a]
";
    let pow2_mod = parse_module(pow2_same);
    let pow2_checked = wf::check(&pow2_mod).expect("wf");
    let pow2_rep = verify_bounds_guard(
        &pow2_checked,
        8,
        &[vec![0x55, 3, 1, 2, 3, 4, 5, 6, 7, 8]],
        &[vec![0x55, 8, 1, 2, 3, 4, 5, 6, 7, 8]],
        10_000,
    )
    .expect("pow2 verify");
    assert!(pow2_rep.instructions_saved > 0);
    assert!(pow2_rep.parity.as_ref().expect("parity").all_passed);

    let vars: Vec<String> = (0..30).map(|i| format!("v{i}")).collect();
    let spilled_src = format!(
        "{}\nprocedure main\n  v25 <=> m[v0];\n  v26 <=> m[v1];\n  v27 <=> m[v2];\n  v28 ^= m[v0];\n  v29 ^= m[v1]",
        vars.join(" ")
    );
    let sp_mod = parse_module(&spilled_src);
    let sp_checked = wf::check(&sp_mod).expect("wf");
    let sp_base = compile_mem(&sp_checked, 6).expect("spilled base");
    let sp_sh =
        compile_with_bounds_mode(&sp_checked, 6, BoundsGuardMode::SharedPerProc).expect("spilled");
    assert!(sp_sh.layout.is_spilled());
    assert!(sp_sh.program.machine.prog.len() < sp_base.program.machine.prog.len());
    let mut sp_ok = vec![0u32; 30];
    sp_ok[0] = 1;
    sp_ok[1] = 2;
    sp_ok[2] = 5;
    sp_ok[25] = 0x11;
    sp_ok[26] = 0x22;
    sp_ok[27] = 0x33;
    sp_ok.extend([10, 20, 30, 40, 50, 60]);
    let mut sp_oob = sp_ok.clone();
    sp_oob[0] = 7;
    let sp_rep =
        verify_bounds_guard(&sp_checked, 6, &[sp_ok], &[sp_oob], 100_000).expect("spilled rep");
    assert!(sp_rep.parity.as_ref().expect("parity").all_passed);
}

#[test]
fn shared_per_proc_is_deterministic_across_compile_par_workers() {
    let mut body = String::from("x y i j k\nprocedure main\n");
    for step in 0..180 {
        let a = if step % 2 == 0 { "i" } else { "j" };
        body.push_str(&format!(
            "  if k == 1 then x <=> m[{a}]; y ^= m[{a}] else skip fi k == 1;\n"
        ));
    }
    body.push_str("  x += 1\n");
    let module = parse_module(&body);
    let checked = wf::check(&module).expect("wf");
    assert!(
        checked.module().main.blocks.len() >= 512,
        "expected >= 512 blocks to exercise compile_par, got {}",
        checked.module().main.blocks.len()
    );

    let per = compile_mem(&checked, 10).expect("per");
    let sh_1 = compile_mem_with_options(
        &checked,
        10,
        CompileOptions::default()
            .with_bounds_guard(BoundsGuardMode::SharedPerProc)
            .with_workers(1),
    )
    .expect("1 worker");
    let sh_4 = compile_mem_with_options(
        &checked,
        10,
        CompileOptions::default()
            .with_bounds_guard(BoundsGuardMode::SharedPerProc)
            .with_workers(4),
    )
    .expect("4 workers");

    assert_eq!(sh_1.asm, sh_4.asm);
    assert_eq!(sh_1.program.machine.prog, sh_4.program.machine.prog);
    assert_eq!(sh_1.blocks, sh_4.blocks);
    assert_eq!(sh_1.stubs(), sh_4.stubs());
    assert!(sh_1.program.machine.prog.len() < per.program.machine.prog.len());

    let ok_store = vec![5, 7, 2, 4, 1, 10, 20, 30, 40, 50, 60, 70, 80, 90, 100];
    let oob_store = vec![5, 7, 10, 4, 1, 10, 20, 30, 40, 50, 60, 70, 80, 90, 100];
    assert_trace_diff_parity("par_600_ok", &per, &sh_1, &ok_store, 500_000);
    let r_oob = run_code_quiet(
        500_000,
        Res::Run(sh_1.load(&oob_store, Dir::Forward)),
        sh_1.program.code(),
    );
    assert_eq!(r_oob.trap(), Some(Trap::TMem));
    assert_eq!(sh_1.core_stop(Trap::TMem, r_oob.machine()), Some(Stop::Mem));
}

#[test]
fn shared_per_proc_msize_zero_and_checkpoint_seek_through_helper() {
    let zero_src = "x y a b\nprocedure main\n  x <=> m[a];\n  y <=> m[b]\n";
    let (z_per, z_sh) = compile_pair(zero_src, 0);
    assert!(z_sh.program.machine.prog.len() < z_per.program.machine.prog.len());
    assert!(z_sh.uses_memory());
    let z_store = vec![11, 22, 0, 0];
    for dir in [Dir::Forward, Dir::Backward] {
        let r = run_code_quiet(
            10_000,
            Res::Run(z_sh.load(&z_store, dir)),
            z_sh.program.code(),
        );
        assert_eq!(r.trap(), Some(Trap::TMem));
        assert_eq!(z_sh.core_stop(Trap::TMem, r.machine()), Some(Stop::Mem));
    }

    let (_, arr_sh) = compile_pair(ARRAY_REVERSE, 6);
    let init = arr_sh.load(&[0, 5, 0, 3, 10, 20, 30, 40, 50, 60], Dir::Forward);
    let idx = recant_emu::checkpoint::CheckpointIndex::from_machine(
        init.clone(),
        Some(arr_sh.program.code()),
        recant_emu::checkpoint::CheckpointConfig::new(8, 10_000),
    )
    .expect("checkpoint index through shared helper");
    assert_eq!(idx.stop_trap(), Some(Trap::THalt));
    let mut bwd_hits = 0usize;
    for t in 0..=idx.total_cycles() {
        let sought = idx.seek(t).expect("seek");
        let linear = run_code_quiet(t, Res::Run(init.clone()), arr_sh.program.code());
        assert_eq!(sought.machine, *linear.machine(), "cycle {t}");
        if sought.direction_used == recant_emu::checkpoint::SeekDirection::Bwd {
            bwd_hits += 1;
        }
    }
    assert!(bwd_hits >= 10);
}

#[test]
fn shared_per_proc_preserves_assert_zero_parity_and_md_escaping() {
    let div_src = "x y a b\nprocedure main\n  x <=> m[a / b];\n  y <=> m[a / b]\n";
    let (per, sh) = compile_pair(div_src, 10);
    for dir in [Dir::Forward, Dir::Backward] {
        assert_eq!(sh.assert_traps(dir), per.assert_traps(dir));
    }
    assert!(!sh.assert_traps(Dir::Forward).is_empty());

    let div_zero = store_with_mem(&[11, 22, 6, 0], 100..110);
    for dir in [Dir::Forward, Dir::Backward] {
        let r_per = per.run(per.load(&div_zero, dir), 10_000);
        let r_sh = sh.run(sh.load(&div_zero, dir), 10_000);
        assert!(matches!(r_per, Outcome::Assert(_)), "per {dir:?}");
        assert!(matches!(r_sh, Outcome::Assert(_)), "sh {dir:?}");
    }

    let div_ok = store_with_mem(&[11, 22, 6, 2], 100..110);
    assert_trace_diff_parity("div_ok", &per, &sh, &div_ok, 10_000);
    let fwd_per = per.run(per.load(&div_ok, Dir::Forward), 10_000);
    let fwd_sh = sh.run(sh.load(&div_ok, Dir::Forward), 10_000);
    assert_eq!(fwd_per, fwd_sh);
    let Outcome::Done(end_store) = fwd_sh else {
        panic!("expected Done, got {fwd_sh:?}");
    };
    assert_eq!(
        sh.run(sh.load(&end_store, Dir::Backward), 10_000),
        Outcome::Done(div_ok)
    );

    let div_oob = store_with_mem(&[11, 22, 20, 2], 100..110);
    let r_oob = sh.run(sh.load(&div_oob, Dir::Forward), 10_000);
    assert!(matches!(
        r_oob,
        Outcome::Trap(Trap::TMem, ref m) if sh.core_stop(Trap::TMem, m) == Some(Stop::Mem)
    ));

    let div_mod = parse_module(div_src);
    let mut rep = compare_bounds_guard(&wf::check(&div_mod).expect("wf"), 10).expect("rep");
    rep.schema_version = "1.0`tick\r\n|pipe".to_string();
    rep.procs[0].name = "main`p\r|x".to_string();
    let md = rep.to_markdown();
    assert!(!md.contains('\r') && md.contains("`1.0'tick  \\|pipe`"));
    assert!(md.contains("| `main'p \\|x` |"));
}
