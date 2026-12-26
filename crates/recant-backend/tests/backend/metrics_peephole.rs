//! End-to-end backend telemetry, reversible profiler integration, and peephole
//! parity tests across real Recant benchmarks.

use recant_backend::metrics::{ModuleMetrics, collect_metrics};
use recant_backend::peephole::{PeepholeConfig, optimize_compiled, optimize_compiled_with};
use recant_backend::{Compiled, compile, compile_mem};
use recant_emu::machine::{Dir, Machine, Res, Trap};
use recant_emu::profile::{ProfileConfig, profile_round_trip, profile_run};
use recant_emu::step::{run, run_code_quiet};
use recant_mir::{lower, wf};
use std::path::PathBuf;

fn compile_bench(rel: &str, msize: u32) -> Compiled {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let path = root.join(rel);
    let src = std::fs::read_to_string(&path).expect("read benchmark");
    let parsed = recant_syntax::contracts::parse_file(&path, &src).expect("parse benchmark");
    let (module, _) = lower::lower_contracted(&parsed).expect("lower benchmark");
    let checked = wf::check(&module).expect("wf check");
    if msize > 0 {
        compile_mem(&checked, msize).expect("compile_mem")
    } else {
        compile(&checked).expect("compile")
    }
}

fn compile_inline(src: &str) -> Compiled {
    let parsed = recant_syntax::parse(src).expect("parse inline");
    let module = lower::lower(&parsed).expect("lower inline");
    let checked = wf::check(&module).expect("wf inline");
    compile(&checked).expect("compile inline")
}

fn build_44_var_high_spill() -> Compiled {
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
    let src = format!(
        "{decls}\n\nprocedure main\n  v0 ^= {expr};\n  v0 += v25;\n  v1 ^= v26 ^ v27 ^ v28;\n  v2 ^= !(v29 == 0);\n  v3 ^= !(v30 == 0)\n"
    );
    compile_inline(&src)
}

fn assert_strict_json(s: &str) {
    struct P<'a> {
        b: &'a [u8],
        i: usize,
    }
    impl<'a> P<'a> {
        fn ws(&mut self) {
            while matches!(self.b.get(self.i), Some(b' ' | b'\t' | b'\n' | b'\r')) {
                self.i += 1;
            }
        }
        fn eat(&mut self, lit: &[u8]) -> Result<(), String> {
            if self.b[self.i..].starts_with(lit) {
                self.i += lit.len();
                Ok(())
            } else {
                Err(format!("bad literal at {}", self.i))
            }
        }
        fn val(&mut self) -> Result<(), String> {
            self.ws();
            match self.b.get(self.i).copied() {
                Some(b'{') => self.seq(b'}', true),
                Some(b'[') => self.seq(b']', false),
                Some(b'"') => self.str_lit(),
                Some(b't') => self.eat(b"true"),
                Some(b'f') => self.eat(b"false"),
                Some(b'n') => self.eat(b"null"),
                Some(b'-' | b'0'..=b'9') => self.num(),
                got => Err(format!("bad json token {got:?} at {}", self.i)),
            }
        }
        fn str_lit(&mut self) -> Result<(), String> {
            self.i += 1;
            while let Some(&c) = self.b.get(self.i) {
                self.i += 1;
                if c == b'"' {
                    return Ok(());
                }
                if c == b'\\' {
                    let e = self.b.get(self.i).copied().ok_or("eof esc")?;
                    self.i += 1;
                    if e == b'u' {
                        for _ in 0..4 {
                            if !self.b.get(self.i).is_some_and(u8::is_ascii_hexdigit) {
                                return Err("bad hex".to_string());
                            }
                            self.i += 1;
                        }
                    } else if !matches!(e, b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't') {
                        return Err("bad escape".to_string());
                    }
                } else if c < 0x20 {
                    return Err("unescaped ctrl".to_string());
                }
            }
            Err("unterminated str".to_string())
        }
        fn num(&mut self) -> Result<(), String> {
            let start = self.i;
            if self.b.get(self.i) == Some(&b'-') {
                self.i += 1;
            }
            match self.b.get(self.i) {
                Some(b'0') => self.i += 1,
                Some(b'1'..=b'9') => {
                    while matches!(self.b.get(self.i), Some(b'0'..=b'9')) {
                        self.i += 1;
                    }
                }
                _ => return Err("bad num".to_string()),
            }
            if self.b.get(self.i) == Some(&b'.') {
                self.i += 1;
                if !matches!(self.b.get(self.i), Some(b'0'..=b'9')) {
                    return Err("bad frac".to_string());
                }
                while matches!(self.b.get(self.i), Some(b'0'..=b'9')) {
                    self.i += 1;
                }
            }
            let txt = std::str::from_utf8(&self.b[start..self.i]).map_err(|_| "utf8")?;
            let f: f64 = txt.parse().map_err(|_| "parse f64")?;
            if !f.is_finite() {
                return Err("non-finite".to_string());
            }
            Ok(())
        }
        fn seq(&mut self, close: u8, is_obj: bool) -> Result<(), String> {
            self.i += 1;
            self.ws();
            if self.b.get(self.i) == Some(&close) {
                self.i += 1;
                return Ok(());
            }
            loop {
                self.ws();
                if is_obj {
                    if self.b.get(self.i) != Some(&b'"') {
                        return Err("bad key".to_string());
                    }
                    self.str_lit()?;
                    self.ws();
                    if self.b.get(self.i) != Some(&b':') {
                        return Err("bad colon".to_string());
                    }
                    self.i += 1;
                }
                self.val()?;
                self.ws();
                match self.b.get(self.i) {
                    Some(b',') => self.i += 1,
                    Some(&b) if b == close => {
                        self.i += 1;
                        return Ok(());
                    }
                    _ => return Err("bad delimiter".to_string()),
                }
            }
        }
    }
    let mut p = P {
        b: s.as_bytes(),
        i: 0,
    };
    p.val()
        .unwrap_or_else(|e| panic!("invalid JSON ({e}): {s}"));
    p.ws();
    assert_eq!(p.i, p.b.len(), "trailing JSON bytes: {s}");
}

fn assert_peephole_forward_and_reverse_parity(
    name: &str,
    orig: &Compiled,
    opt: &Compiled,
    store: &[u32],
    input: &[u32],
    limit: u64,
) {
    let mut m_orig = orig.load(store, Dir::Forward);
    let mut m_opt = opt.load(store, Dir::Forward);
    for &w in input {
        m_orig.input.push_back(w);
        m_opt.input.push_back(w);
    }

    let r_orig = run_code_quiet(limit, Res::Run(m_orig), orig.program.code());
    let r_opt = run_code_quiet(limit, Res::Run(m_opt), opt.program.code());

    assert_eq!(r_orig.trap(), r_opt.trap(), "{name}: forward trap mismatch");
    let end_orig = r_orig.machine();
    let end_opt = r_opt.machine();
    assert_eq!(
        orig.clean(end_orig),
        opt.clean(end_opt),
        "{name}: forward clean parity"
    );
    assert_eq!(
        orig.store(end_orig),
        opt.store(end_opt),
        "{name}: forward store parity"
    );
    assert_eq!(end_orig.regs, end_opt.regs, "{name}: forward regs parity");
    let stack_start = orig.layout.stack_start() as usize;
    assert_eq!(
        &end_orig.mem[..=stack_start.min(end_orig.mem.len().saturating_sub(1))],
        &end_opt.mem[..=stack_start.min(end_opt.mem.len().saturating_sub(1))],
        "{name}: forward data+frame mem parity"
    );
    if r_orig.trap() == Some(Trap::THalt) {
        assert_eq!(end_orig.mem, end_opt.mem, "{name}: forward full mem parity");
    }
    assert_eq!(end_orig.park, end_opt.park, "{name}: forward park parity");
    assert_eq!(
        end_orig.output, end_opt.output,
        "{name}: forward output parity"
    );

    let b_orig = run_code_quiet(
        limit,
        Res::Run(end_orig.with_dir(Dir::Backward)),
        orig.program.code(),
    );
    let b_opt = run_code_quiet(
        limit,
        Res::Run(end_opt.with_dir(Dir::Backward)),
        opt.program.code(),
    );
    assert_eq!(
        b_orig.trap(),
        b_opt.trap(),
        "{name}: backward trap mismatch"
    );
    let back_orig = b_orig.machine();
    let back_opt = b_opt.machine();
    assert_eq!(
        back_orig.regs, back_opt.regs,
        "{name}: backward regs parity"
    );
    assert_eq!(
        &back_orig.mem[..=stack_start.min(back_orig.mem.len().saturating_sub(1))],
        &back_opt.mem[..=stack_start.min(back_opt.mem.len().saturating_sub(1))],
        "{name}: backward data+frame mem parity"
    );
    if b_orig.trap() == Some(Trap::TPc) {
        assert_eq!(
            back_orig.mem, back_opt.mem,
            "{name}: backward full mem parity"
        );
    }
    assert_eq!(
        back_orig.park, back_opt.park,
        "{name}: backward park parity"
    );
    assert_eq!(
        orig.store(back_orig),
        opt.store(back_opt),
        "{name}: backward store parity"
    );
}

#[test]
fn real_benchmarks_metrics_peephole_and_lockstep_parity() {
    let cases = [
        ("spec/bench/chacha20_uncall.rc", 0u32, 3u32),
        ("spec/bench/fft256.rc", 1024, 5),
        ("spec/bench/bitonic8.rc", 0, 10),
        ("spec/bench/wide64.rc", 0, 10),
    ];
    let mut total_removed_across_benches = 0usize;
    for (rel, msize, input_n) in cases {
        let compiled = compile_bench(rel, msize);
        let m1 = collect_metrics(&compiled);
        let m2 = ModuleMetrics::from_compiled(&compiled);
        assert_eq!(m1, m2, "{rel}: metrics must be deterministic");
        assert_eq!(
            m1.total_instructions,
            compiled.program.machine.prog.len(),
            "{rel}: instruction count"
        );
        assert_eq!(m1.total_code_bytes, m1.total_instructions * 4);
        assert_eq!(
            m1.procs.iter().map(|p| p.instruction_count).sum::<usize>(),
            m1.total_instructions
        );
        assert_strict_json(&m1.to_json());
        assert!(
            m1.to_markdown()
                .contains("# Backend Register-Pressure & Spill Telemetry")
        );

        let opt = optimize_compiled(&compiled).expect("peephole compiled");
        assert_eq!(opt.delta.instructions_before, m1.total_instructions);
        assert_eq!(
            opt.delta.instructions_after,
            opt.compiled.program.machine.prog.len()
        );
        assert_eq!(opt.delta.instructions_removed, opt.delta.pairs_removed * 2);
        assert_eq!(
            opt.delta.code_bytes_saved,
            opt.delta.instructions_removed * 4
        );
        assert_strict_json(&opt.to_json());
        assert_strict_json(&opt.delta.to_json());
        assert!(
            opt.to_markdown()
                .contains("# Reversible Backend Peephole Delta")
        );
        println!(
            "{rel}: insns {} -> {} (-{} / -{} pairs, spill_exch {} -> {}, spill_addr {} -> {})",
            opt.delta.instructions_before,
            opt.delta.instructions_after,
            opt.delta.instructions_removed,
            opt.delta.pairs_removed,
            opt.delta.spill_exch_before,
            opt.delta.spill_exch_after,
            opt.delta.spill_addr_before,
            opt.delta.spill_addr_after,
        );
        total_removed_across_benches += opt.delta.instructions_removed;

        let store = vec![0u32; compiled.layout.vars() + msize as usize];
        assert_peephole_forward_and_reverse_parity(
            rel,
            &compiled,
            &opt.compiled,
            &store,
            &[input_n],
            5_000_000,
        );

        let strict_cfg = PeepholeConfig {
            fold_across_step_labels: false,
            max_window: 0,
            max_passes: 2,
        };
        let opt_strict = optimize_compiled_with(&compiled, strict_cfg).expect("strict peephole");
        assert!(opt_strict.delta.instructions_after <= opt_strict.delta.instructions_before);
        assert_peephole_forward_and_reverse_parity(
            rel,
            &compiled,
            &opt_strict.compiled,
            &store,
            &[input_n],
            5_000_000,
        );
    }

    let chacha = compile_bench("spec/bench/chacha20_uncall.rc", 0);
    let chacha_m = collect_metrics(&chacha);
    assert!(chacha_m.is_spilled);
    assert!(chacha_m.total_call_count > 0);
    assert!(chacha_m.total_uncall_count > 0);
    assert!(chacha_m.total_spill_exch > 0);
    assert!(chacha_m.total_spill_addr_setup > 0);
    assert!(chacha_m.stack_frame_words > 0);

    let wide = build_44_var_high_spill();
    let wide_m = collect_metrics(&wide);
    assert!(wide_m.is_spilled);
    assert!(wide_m.spilled_vars > 0);
    assert!(wide_m.total_spill_exch > 0);
    assert!(wide_m.total_spill_addr_setup > 0);
    assert!(wide_m.register_pressure_peak >= 16);

    let wide_opt = optimize_compiled(&wide).expect("peephole 44-var");
    assert!(
        wide_opt.delta.instructions_removed > 0 || total_removed_across_benches > 0,
        "expected real benchmark or 44-var peephole savings"
    );
    let init_vals: Vec<u32> = (0..44)
        .map(|i| (i as u32).wrapping_mul(0x9e37_79b9))
        .collect();
    assert_peephole_forward_and_reverse_parity(
        "44-var-high-spill",
        &wide,
        &wide_opt.compiled,
        &init_vals,
        &[],
        100_000,
    );
}

#[test]
fn compiled_kernels_profile_zero_drift_and_symmetry_round_trip() {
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
    let rev = compile_inline(rev_src);
    let rev_metrics = collect_metrics(&rev);
    let init_store = [16u32, 0, 0x1234_5678, 0x9abc_def0, 0x0fed_cba9];
    let init_m = rev.load(&init_store, Dir::Forward);

    let cfg = ProfileConfig::default()
        .with_step_limit(100_000)
        .with_top_k_pcs(10)
        .with_top_k_procs(5)
        .with_proc_spans(rev_metrics.proc_spans())
        .with_stack_base(rev.layout.stack_start());

    let (prof_fwd, prof_work) =
        recant_meter::measure(|| profile_run(init_m.clone(), Some(rev.program.code()), &cfg));
    let (plain_fwd, plain_work) = recant_meter::measure(|| run(100_000, Res::Run(init_m.clone())));
    assert_eq!(prof_fwd.result, plain_fwd);
    assert_eq!(
        prof_work.get(recant_meter::Unit::Emu),
        plain_work.get(recant_meter::Unit::Emu)
    );
    assert_eq!(prof_fwd.report.stop_trap, Some(Trap::THalt));
    assert_eq!(prof_fwd.report.hot_procs.len(), 2);

    let sym = profile_round_trip(init_m, Some(rev.program.code()), &cfg);
    assert!(sym.symmetric, "mismatches: {:?}", sym.mismatches);
    assert_strict_json(&sym.to_json());

    let wide = build_44_var_high_spill();
    let wide_opt = optimize_compiled(&wide).expect("opt wide");
    let wide_store: Vec<u32> = (0..44)
        .map(|i| (i as u32).wrapping_mul(0x27d4_eb2d))
        .collect();
    let wide_m = wide_opt.compiled.load(&wide_store, Dir::Forward);
    let wide_cfg = ProfileConfig::default()
        .with_step_limit(100_000)
        .with_proc_spans(wide_opt.after.proc_spans());
    let wide_sym = profile_round_trip(wide_m, Some(wide_opt.compiled.program.code()), &wide_cfg);
    assert!(
        wide_sym.symmetric,
        "44-var opt symmetry: {:?}",
        wide_sym.mismatches
    );
    assert_strict_json(&wide_sym.to_json());

    let chacha = compile_bench("spec/bench/chacha20_uncall.rc", 0);
    let chacha_metrics = collect_metrics(&chacha);
    let mut cm: Machine = chacha.load(&vec![0u32; chacha.layout.vars()], Dir::Forward);
    cm.input.push_back(1);
    let chacha_cfg = ProfileConfig::default()
        .with_step_limit(2_000_000)
        .with_proc_spans(chacha_metrics.proc_spans())
        .with_stack_base(chacha.layout.stack_start());
    let chacha_prof = profile_run(cm.clone(), Some(chacha.program.code()), &chacha_cfg);
    let chacha_ref = run_code_quiet(2_000_000, Res::Run(cm), chacha.program.code());
    assert_eq!(chacha_prof.result, chacha_ref);
    assert!(chacha_prof.report.total_steps > 500);
    assert!(chacha_prof.report.memory.exch_count > 0);
    assert_strict_json(&chacha_prof.report.to_json());
}
