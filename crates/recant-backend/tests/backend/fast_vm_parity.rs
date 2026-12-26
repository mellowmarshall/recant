use recant_backend::regs::Home;
use recant_backend::size::Sizes;
use recant_backend::{Compiled, compile, compile_mem};
use recant_emu::machine::{Dir, Machine, Res, Trap};
use recant_emu::step::{run, run_code, run_code_quiet, step};
use recant_mir::{lower, wf};
use std::collections::HashSet;
use std::path::PathBuf;

fn fnv1a_hex(bytes: &[u8]) -> String {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{h:016x}")
}

fn ref_run_quiet(limit: u64, mut m: Machine) -> (Res, u64) {
    for i in 0..limit {
        if let Err(t) = step(&mut m) {
            return (Res::Stop(t, m), i + 1);
        }
    }
    (Res::Run(m), limit)
}

fn clean_reference(c: &Compiled, m: &Machine) -> bool {
    let homes: HashSet<Home> = (0..c.layout.vars()).map(|i| c.layout.home(i)).collect();
    let msize = c.layout.msize() as usize;
    let regs_ok = m.regs.iter().enumerate().all(|(r, v)| {
        *v == 0 || homes.contains(&Home::Reg(recant_emu::isa::Reg::from_bits(r as u32)))
    });
    let mem_ok = m
        .mem
        .iter()
        .enumerate()
        .all(|(a, v)| *v == 0 || a < msize || homes.contains(&Home::Word(a as u32)));
    let park_ok = m.park.iter().enumerate().all(|(r, &f)| {
        f == 0 || homes.contains(&Home::Reg(recant_emu::isa::Reg::from_bits(r as u32)))
    });
    regs_ok && mem_ok && m.br == 0 && park_ok
}

fn compile_benchmark(rel: &str, msize: u32) -> (Compiled, u64, usize) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let path = root.join(rel);
    let src = std::fs::read_to_string(&path).expect("read benchmark");
    let parsed = recant_syntax::contracts::parse_file(&path, &src).expect("parse benchmark");
    let (module, _) = lower::lower_contracted(&parsed).expect("lower benchmark");
    let checked = wf::check(&module).expect("wf check");
    let (compiled, work) = recant_meter::measure(|| {
        if msize > 0 {
            compile_mem(&checked, msize).expect("compile_mem")
        } else {
            compile(&checked).expect("compile")
        }
    });
    let sizes_len = Sizes::of(&checked).expect("Sizes::of").len();
    (compiled, work.get(recant_meter::Unit::Compile), sizes_len)
}

#[test]
fn compiled_benchmarks_zero_drift_and_bit_exact_fast_vm_parity() {
    let cases = [
        (
            "spec/bench/chacha20_uncall.rc",
            0u32,
            30u32,
            "fb0b32d6ad5b971a",
            Some(790usize),
        ),
        (
            "spec/bench/chacha20_burn.rc",
            0,
            30,
            "770e58d16e3746e6",
            None,
        ),
        ("spec/bench/crc32.rc", 0, 500, "1edaf88ce6419de8", Some(117)),
        (
            "spec/bench/siphash.rc",
            0,
            500,
            "9d3321d322e23d9a",
            Some(106),
        ),
        (
            "spec/bench/bitonic8.rc",
            0,
            200,
            "461efe992db74468",
            Some(2242),
        ),
        ("spec/bench/wide64.rc", 0, 50, "c1949abf9def0288", None),
        (
            "spec/bench/fft256.rc",
            1024,
            5,
            "f6a3273549fad250",
            Some(80482),
        ),
    ];
    for (rel, msize, input_n, want_hash, want_sizes_len) in cases {
        let (compiled, compile_work, sizes_len) = compile_benchmark(rel, msize);
        assert_eq!(
            fnv1a_hex(compiled.asm.as_bytes()),
            want_hash,
            "{rel}: PISA-T asm instruction stream drifted"
        );
        assert_eq!(
            compile_work,
            compiled.program.lines.len() as u64,
            "{rel}: Unit::Compile meter drift"
        );
        if msize == 0 {
            assert_eq!(
                sizes_len,
                compiled.program.machine.prog.len(),
                "{rel}: Sizes::of mismatch with compile"
            );
        }
        if let Some(expected) = want_sizes_len {
            assert_eq!(sizes_len, expected, "{rel}: Sizes::of length drift");
        }

        let store = vec![0u32; compiled.layout.vars() + msize as usize];
        let mut init = compiled.load(&store, Dir::Forward);
        init.input.push_back(input_n);
        let code = compiled.program.code();
        let limit = 5_000_000u64;

        let (ref_fwd, ref_steps) = ref_run_quiet(limit, init.clone());
        let (quiet_fwd, quiet_work) =
            recant_meter::measure(|| run_code_quiet(limit, Res::Run(init.clone()), code));
        let (run_fwd, run_work) = recant_meter::measure(|| run(limit, Res::Run(init.clone())));
        let mut obs_count = 0u64;
        let (obs_fwd, obs_work) = recant_meter::measure(|| {
            run_code(limit, Res::Run(init.clone()), code, |_| obs_count += 1)
        });

        assert_eq!(quiet_fwd, ref_fwd, "{rel}: fwd run_code_quiet parity");
        assert_eq!(run_fwd, ref_fwd, "{rel}: fwd run parity");
        assert_eq!(obs_fwd, ref_fwd, "{rel}: fwd run_code parity");
        assert_eq!(
            quiet_work.get(recant_meter::Unit::Emu),
            ref_steps,
            "{rel}: fwd quiet Emu meter"
        );
        assert_eq!(
            run_work.get(recant_meter::Unit::Emu),
            ref_steps,
            "{rel}: fwd run Emu meter"
        );
        assert_eq!(
            obs_work.get(recant_meter::Unit::Emu),
            ref_steps,
            "{rel}: fwd obs Emu meter"
        );
        assert_eq!(obs_count, ref_steps, "{rel}: fwd obs callback count");

        let Res::Stop(trap, end_m) = quiet_fwd else {
            panic!("{rel}: expected Stop, got {quiet_fwd:?}");
        };
        assert_eq!(
            compiled.clean(&end_m),
            clean_reference(&compiled, &end_m),
            "{rel}: Compiled::clean parity"
        );
        if msize == 0 {
            assert_eq!(trap, Trap::THalt, "{rel}: expected THalt");
            assert!(compiled.clean(&end_m), "{rel}: machine should be clean");
        } else {
            assert_eq!(trap, Trap::TMem, "{rel}: expected TMem trap parity");
        }

        let bwd_start = end_m.with_dir(Dir::Backward);
        let (ref_bwd, ref_bwd_steps) = ref_run_quiet(limit, bwd_start.clone());
        let (quiet_bwd, quiet_bwd_work) =
            recant_meter::measure(|| run_code_quiet(limit, Res::Run(bwd_start.clone()), code));
        let (run_bwd, run_bwd_work) =
            recant_meter::measure(|| run(limit, Res::Run(bwd_start.clone())));
        assert_eq!(quiet_bwd, ref_bwd, "{rel}: bwd run_code_quiet parity");
        assert_eq!(run_bwd, ref_bwd, "{rel}: bwd run parity");
        assert_eq!(
            quiet_bwd_work.get(recant_meter::Unit::Emu),
            ref_bwd_steps,
            "{rel}: bwd quiet Emu meter"
        );
        assert_eq!(
            run_bwd_work.get(recant_meter::Unit::Emu),
            ref_bwd_steps,
            "{rel}: bwd run Emu meter"
        );
    }

    let rev_src = "\
n i a b c

procedure mix
  a += b;
  c ^= a;
  c rotl= 7;
  b += c;
  a ^= b;
  a rotl= 11

procedure main
  from i == 0 do
    skip
  loop
    call mix;
    i += 1
  until i == n
";
    let parsed = recant_syntax::parse(rev_src).expect("parse reversible");
    let module = lower::lower(&parsed).expect("lower reversible");
    let checked = wf::check(&module).expect("wf reversible");
    let compiled = compile(&checked).expect("compile reversible");
    let code = compiled.program.code();
    let init = compiled.load(
        &[64, 0, 0x1234_5678, 0x9abc_def0, 0x0fed_cba9],
        Dir::Forward,
    );
    let (fwd_ref, fwd_steps) = ref_run_quiet(100_000, init.clone());
    let (fwd_fast, fwd_work) =
        recant_meter::measure(|| run_code_quiet(100_000, Res::Run(init.clone()), code));
    assert_eq!(fwd_fast, fwd_ref);
    assert_eq!(fwd_work.get(recant_meter::Unit::Emu), fwd_steps);
    let Res::Stop(Trap::THalt, end_m) = fwd_fast else {
        panic!("expected THalt on reversible program");
    };
    let bwd_start = end_m.with_dir(Dir::Backward);
    let (bwd_ref, bwd_steps) = ref_run_quiet(100_000, bwd_start.clone());
    let (bwd_fast, bwd_work) =
        recant_meter::measure(|| run_code_quiet(100_000, Res::Run(bwd_start), code));
    assert_eq!(bwd_fast, bwd_ref);
    assert_eq!(bwd_work.get(recant_meter::Unit::Emu), bwd_steps);
    let Res::Stop(Trap::TPc, restored) = bwd_fast else {
        panic!("expected TPc on reversible backward run, got {bwd_fast:?}");
    };
    assert_eq!(restored.regs, init.regs);
    assert_eq!(restored.mem, init.mem);
}

#[test]
fn parallel_spilled_compile_is_deterministic_and_clean_exact() {
    let (first, _, _) = compile_benchmark("spec/bench/fft256.rc", 1024);
    let (second, _, _) = compile_benchmark("spec/bench/fft256.rc", 1024);
    assert_eq!(first.asm, second.asm);
    assert_eq!(first.program.machine.prog, second.program.machine.prog);
    assert_eq!(first.program.labels, second.program.labels);
    assert_eq!(first.steps, second.steps);
    assert_eq!(first.flows, second.flows);
    assert_eq!(first.blocks, second.blocks);
    assert_eq!(first.cancels, second.cancels);

    let store = vec![0u32; first.layout.vars() + 1024];
    let mut dirty = first.load(&store, Dir::Forward);
    assert_eq!(first.clean(&dirty), clean_reference(&first, &dirty));
    dirty.mem[1024] = 1;
    assert!(!first.clean(&dirty));
    assert_eq!(first.clean(&dirty), clean_reference(&first, &dirty));
    dirty.mem[1024] = 0;
    let stack_word = first.layout.stack_start() as usize + 1;
    dirty.mem[stack_word] = 9;
    assert!(!first.clean(&dirty));
    assert_eq!(first.clean(&dirty), clean_reference(&first, &dirty));
    dirty.mem[stack_word] = 0;
    dirty.park[1] = 1;
    assert!(first.clean(&dirty));
    assert_eq!(first.clean(&dirty), clean_reference(&first, &dirty));
    dirty.park[29] = 1;
    assert!(!first.clean(&dirty));
    assert_eq!(first.clean(&dirty), clean_reference(&first, &dirty));
}

#[test]
fn compiled_compute_kernel_and_wide_spilled_stretch_parity() {
    let (compiled, _, _) = compile_benchmark("spec/bench/bitonic8.rc", 0);
    let store = vec![0u32; compiled.layout.vars()];
    let mut init = compiled.load(&store, Dir::Forward);
    init.input.push_back(200);
    let code = compiled.program.code();
    let limit = 5_000_000u64;

    let (ref_res, ref_steps) = ref_run_quiet(limit, init.clone());
    let (fast_res, fast_work) =
        recant_meter::measure(|| run_code_quiet(limit, Res::Run(init), code));
    assert_eq!(fast_res, ref_res);
    assert_eq!(fast_work.get(recant_meter::Unit::Emu), ref_steps);
    assert!(ref_steps > 500_000);

    let mut decls = String::new();
    let mut expr = String::new();
    for i in 0..44 {
        if i > 0 {
            decls.push(' ');
        }
        decls.push_str(&format!("v{i}"));
    }
    for i in 1..44 {
        if i > 1 {
            expr.push_str(" ^ ");
        }
        expr.push_str(&format!("v{i}"));
    }
    let wide_src = format!(
        "{decls}\n\nprocedure main\n  v0 ^= {expr};\n  v0 += v25;\n  v1 ^= v26 ^ v27 ^ v28\n"
    );
    let parsed = recant_syntax::parse(&wide_src).expect("parse wide spilled");
    let module = lower::lower(&parsed).expect("lower wide spilled");
    let checked = wf::check(&module).expect("wf wide spilled");
    let wide = compile(&checked).expect("compile wide spilled");
    assert!(wide.layout.is_spilled());
    let init_vals: Vec<u32> = (0..44)
        .map(|i| (i as u32).wrapping_mul(0x9e37_79b9))
        .collect();
    let m = wide.load(&init_vals, Dir::Forward);
    let (w_ref, w_steps) = ref_run_quiet(100_000, m.clone());
    let (w_fast, w_work) =
        recant_meter::measure(|| run_code_quiet(100_000, Res::Run(m.clone()), wide.program.code()));
    assert_eq!(w_fast, w_ref);
    assert_eq!(w_work.get(recant_meter::Unit::Emu), w_steps);
    let Res::Stop(Trap::THalt, end_m) = w_fast else {
        panic!("expected THalt on wide spilled stretch");
    };
    let bwd_start = end_m.with_dir(Dir::Backward);
    let (wb_ref, wb_steps) = ref_run_quiet(100_000, bwd_start.clone());
    let (wb_fast, wb_work) =
        recant_meter::measure(|| run_code_quiet(100_000, Res::Run(bwd_start), wide.program.code()));
    assert_eq!(wb_fast, wb_ref);
    assert_eq!(wb_work.get(recant_meter::Unit::Emu), wb_steps);
    let Res::Stop(Trap::TPc, restored) = wb_fast else {
        panic!("expected TPc on wide spilled backward run");
    };
    assert_eq!(restored.regs, m.regs);
    assert_eq!(restored.mem, m.mem);
}
