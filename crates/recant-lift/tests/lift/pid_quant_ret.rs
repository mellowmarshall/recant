//! Real-IR lift, forward & backward R-MIR and PISA-T execution parity,
//! closed-loop PID lifecycle (`new -> step* -> integrator -> reset ->
//! integrator -> step*`), `Activation::relu -> requantize` chain, dual-reader
//! near misses, and semantic mutants for `PidQ15::integrator`,
//! `PidQ15::reset`, and `Activation::relu` (#1603).

use crate::pid_quant_ret_ir::{self, COMPUTED_RET_I64_SYM, TargetFn};
use crate::pid_quant_ret_near::{self, Mode};
use recant_backend::exec::Outcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::wrap::FUEL;
use recant_lift::{Contract, Lifted};
use recant_mir::interp::run;
use recant_mir::ir::Dir;
use recant_workloads::pid::{GainsQ16, PidQ15};
use recant_workloads::quant::{Activation, Requant, requantize};

fn whole_dbg0() -> &'static str {
    pid_quant_ret_ir::whole_dbg0(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn whole_dbg2() -> &'static str {
    pid_quant_ret_ir::whole_dbg2(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn run_both(
    c: &recant_mir::wf::Checked<'_>,
    b: &recant_backend::Compiled,
    start: &[u32],
    label: &str,
) -> Vec<u32> {
    let got = run(c, Dir::Forward, FUEL, 64, start)
        .unwrap_or_else(|e| panic!("{label} fwd interp: {e:?}"));
    assert_eq!(
        run(c, Dir::Backward, FUEL, 64, &got),
        Ok(start.to_vec()),
        "{label} bwd"
    );
    for (from, to, dir) in [
        (start, &got[..], EmuDir::Forward),
        (&got[..], start, EmuDir::Backward),
    ] {
        match b.run(b.load(from, dir), 10_000_000) {
            Outcome::Done(m) => assert_eq!(&m[..], to, "{label} emu {dir:?}"),
            o => panic!("{label} emu {dir:?}: {o:?}"),
        }
    }
    got
}

fn exec_mem(l: &Lifted, args: &[u32], mem: &[u32], label: &str) -> (Vec<u32>, Vec<u32>) {
    let w = l.memory.as_ref().expect("memory wrapper");
    assert!(!crate::support::has_burn(&w.module), "{label}: zero Burn");
    let c = recant_mir::wf::check(&w.module).expect("checked");
    assert_eq!(recant_mir::park::check(&c), Ok(()), "{label}: park check");
    let b = recant_backend::compile_mem(&c, w.msize()).expect("compile_mem");
    let mut start = w.store(l, args);
    start.extend_from_slice(mem);
    let got = run_both(&c, &b, &start, label);
    let vars_len = w.program.vars.len();
    let stored = w.memory.words.iter().filter(|x| x.stored).count();
    let ret_outs = &l.outputs[..l.outputs.len() - stored];
    for (idx, &val) in got[..vars_len].iter().enumerate() {
        let kept_in = l.contract == Contract::Copy && idx < l.inputs.len();
        if !kept_in && !ret_outs.contains(&idx) {
            assert_eq!(val, 0, "{label}: dirty ancilla var {idx} = {val:#x}");
        }
    }
    (
        ret_outs.iter().map(|&idx| got[idx]).collect(),
        got[vars_len..].to_vec(),
    )
}

fn exec_scalar(l: &Lifted, args: &[u32], label: &str) -> Vec<u32> {
    assert!(!crate::support::has_burn(&l.module), "{label}: zero Burn");
    let c = l.checked().expect("checked");
    assert_eq!(recant_mir::park::check(&c), Ok(()), "{label}: park check");
    let b = recant_backend::compile(&c).expect("compile");
    let start = l.store(args);
    let got = run_both(&c, &b, &start, label);
    for (idx, &val) in got.iter().enumerate() {
        if idx >= args.len() && !l.outputs.contains(&idx) {
            assert_eq!(val, 0, "{label}: dirty ancilla var {idx} = {val:#x}");
        }
    }
    l.outputs.iter().map(|&idx| got[idx]).collect()
}

fn pisa_prog(l: &Lifted) -> Vec<u32> {
    match &l.memory {
        Some(w) => {
            let c = recant_mir::wf::check(&w.module).expect("checked");
            recant_backend::compile_mem(&c, w.msize())
                .expect("compile_mem")
                .program
                .machine
                .prog
        }
        None => {
            recant_backend::compile(&l.checked().expect("checked"))
                .expect("compile")
                .program
                .machine
                .prog
        }
    }
}

fn pack_pid_mem16(words: &[u32], junk_prev: i16) -> Vec<u32> {
    let mut mem = vec![0u32; 16];
    let slots = [0, 2, 4, 6, 8, 10, 11, 12];
    for (&s, &w) in slots.iter().zip(words) {
        mem[s] = w;
    }
    mem[13] = u32::from(junk_prev as u16);
    mem
}

fn mem16_to_mem8(m16: &[u32]) -> [u32; 8] {
    [
        m16[0],
        m16[2],
        m16[4],
        m16[6],
        m16[8],
        (m16[10] & 0xffff) | ((m16[11] & 0xffff) << 16),
        (m16[12] & 0xffff) | ((m16[13] & 0xffff) << 16),
        0xdead_beef,
    ]
}

fn i64_from_words(words: &[u32]) -> i64 {
    ((u64::from(words[1]) << 32) | u64::from(words[0])) as i64
}

fn check_integrator(label: &str, ir: &str) -> (Lifted, Vec<u32>) {
    let sym = pid_quant_ret_ir::integrator_sym(ir);
    let l = recant_lift::lift(ir, &sym).unwrap_or_else(|e| panic!("{label} integrator: {e}"));
    let w = l.memory.as_ref().expect("integrator memory");
    assert_eq!(
        (l.contract, l.stats.ancillas, l.stats.uncompute, w.msize()),
        (Contract::Consume, 0, 0, 8),
        "{label}"
    );
    assert_eq!(
        (&l.inputs[..], &l.outputs[..], &l.out_widths[..]),
        (&[32, 32][..], &[0, 1][..], &[32, 32][..])
    );
    assert!(
        l.panics.is_empty() && w.memory.words.iter().all(|x| !x.stored),
        "{label}"
    );
    let vals: [i64; 10] = [
        0,
        1,
        -1,
        42_000,
        -42_000,
        i64::MIN,
        i64::MAX,
        0x0123_4567_89ab_cdef_u64 as i64,
        0x8000_0000_ffff_ffff_u64 as i64,
        0x7fff_ffff_8000_0000_u64 as i64,
    ];
    for v in vals {
        let (lo, hi) = ((v as u64) as u32, ((v as u64) >> 32) as u32);
        let mem = [lo, hi, 0x1122, 0x3344, 0x5566, 0x7788, 0x99aa, 0xbbcc];
        let (out, end_mem) = exec_mem(&l, &[], &mem, &format!("{label} int {v:#x}"));
        assert_eq!(
            (&out[..], &end_mem[..], i64_from_words(&out)),
            (&[lo, hi][..], &mem[..], v)
        );
    }
    let prog = pisa_prog(&l);
    (l, prog)
}

fn check_reset(label: &str, ir: &str) -> (Lifted, Vec<u32>) {
    let sym = pid_quant_ret_ir::reset_sym(ir);
    let l = recant_lift::lift(ir, &sym).unwrap_or_else(|e| panic!("{label} reset: {e}"));
    let w = l.memory.as_ref().expect("reset memory");
    let stored = w.memory.words.iter().filter(|x| x.stored).count();
    assert_eq!(
        (l.contract, w.msize(), stored),
        (Contract::Copy, 16, 3),
        "{label}"
    );
    assert_eq!(
        (&l.inputs[..], &l.out_widths[..]),
        (&[32, 32, 16][..], &[32, 32, 16][..])
    );
    assert!(
        l.panics.is_empty() && w.program.vars.len() < l.program.vars.len(),
        "{label}"
    );
    let cases: [(i64, u32, u32); 6] = [
        (0, 0, 0x1234),
        (-1, 1, 0xffff),
        (i64::MIN, 1, 0x8000),
        (i64::MAX, 1, 0x7fff),
        (0x0123_4567_89ab_cdef_u64 as i64, 1, 0xcafe),
        (-987_654_321_012, 0, 0xbeef),
    ];
    for (idx, &(integ, tag, payload)) in cases.iter().enumerate() {
        let mut mem = [0x5a5a_0001u32; 16];
        mem[0] = (integ as u64) as u32;
        mem[2] = ((integ as u64) >> 32) as u32;
        (mem[4], mem[6], mem[8]) = (98_304, 32_768, 16_384);
        (mem[10], mem[11]) = (u32::from((-16_000i16) as u16), u32::from(16_000i16 as u16));
        (mem[12], mem[13]) = (tag, payload);
        let (_, end_mem) = exec_mem(&l, &[], &mem, &format!("{label} reset case={idx}"));
        let mut want = mem;
        (want[0], want[2], want[12]) = (0, 0, 0);
        assert_eq!(end_mem, want, "{label} reset case={idx}");
    }
    let prog = pisa_prog(&l);
    (l, prog)
}

fn check_closed_loop_pid(label: &str, ir: &str) {
    let l_new = recant_lift::lift(ir, &pid_quant_ret_ir::pid_new_sym(ir)).expect("new");
    let l_step = recant_lift::lift(ir, &pid_quant_ret_ir::pid_step_sym(ir)).expect("step");
    let l_int = recant_lift::lift(ir, &pid_quant_ret_ir::integrator_sym(ir)).expect("integrator");
    let l_rst = recant_lift::lift(ir, &pid_quant_ret_ir::reset_sym(ir)).expect("reset");

    let gains = GainsQ16 {
        kp: 98_304,
        ki: 32_768,
        kd: 16_384,
    };
    let mut native = PidQ15::new(gains, -16_000, 16_000);
    let gains_mem = [gains.kp as u32, gains.ki as u32, gains.kd as u32];
    let (init_words, _) = exec_mem(
        &l_new,
        &[u32::from((-16_000i16) as u16), u32::from(16_000i16 as u16)],
        &gains_mem,
        &format!("{label} lifecycle new"),
    );
    let mut mem = pack_pid_mem16(&init_words, 12_345);

    for (k, &(sp, meas)) in [(10_000i16, 2_000i16), (10_000, 6_000), (-8_000, 9_500)]
        .iter()
        .enumerate()
    {
        let want_u = native.step(sp, meas);
        let (out, next) = exec_mem(
            &l_step,
            &[u32::from(sp as u16), u32::from(meas as u16)],
            &mem,
            &format!("{label} lifecycle step1[{k}]"),
        );
        assert_eq!(out[0] as u16 as i16, want_u, "{label} step1[{k}] u");
        mem = next;
    }

    let (int_before, _) = exec_mem(&l_int, &[], &mem16_to_mem8(&mem), label);
    let got_before = i64_from_words(&int_before);
    assert_eq!(got_before, native.integrator(), "{label} integ before");
    assert_ne!(got_before, 0, "{label} non-zero integ before reset");

    native.reset();
    let (_, mem_after) = exec_mem(&l_rst, &[], &mem, label);
    assert_eq!((mem_after[12], mem_after[13]), (0, mem[13]), "{label}");
    mem = mem_after;

    let (int_after, _) = exec_mem(&l_int, &[], &mem16_to_mem8(&mem), label);
    assert_eq!(
        (i64_from_words(&int_after), native.integrator()),
        (0, 0),
        "{label} integ zero"
    );

    let mut fresh = PidQ15::new(gains, -16_000, 16_000);
    for (k, &(sp, meas)) in [(4_000i16, -7_500i16), (4_000, 1_000)].iter().enumerate() {
        let (want_u, fresh_u) = (native.step(sp, meas), fresh.step(sp, meas));
        assert_eq!(want_u, fresh_u, "{label} no derivative kick");
        let (out, next) = exec_mem(
            &l_step,
            &[u32::from(sp as u16), u32::from(meas as u16)],
            &mem,
            &format!("{label} lifecycle step2[{k}]"),
        );
        assert_eq!(out[0] as u16 as i16, want_u, "{label} step2[{k}] u");
        mem = next;
    }
    let (int_end, _) = exec_mem(
        &l_int,
        &[],
        &mem16_to_mem8(&mem),
        &format!("{label} int end"),
    );
    assert_eq!(
        i64_from_words(&int_end),
        native.integrator(),
        "{label} integ end"
    );
}

fn check_relu(label: &str, ir: &str) -> (Lifted, Vec<u32>) {
    let sym = pid_quant_ret_ir::relu_sym(ir);
    let l = recant_lift::lift(ir, &sym).unwrap_or_else(|e| panic!("{label} relu: {e}"));
    assert_eq!(
        (
            l.contract,
            l.memory.is_none(),
            l.outputs.len(),
            l.panics.is_empty()
        ),
        (Contract::Copy, true, 2, true)
    );
    assert_eq!((&l.inputs[..], &l.out_widths[..]), (&[8][..], &[8, 8][..]));
    let prog = pisa_prog(&l);

    for zp in i8::MIN..=i8::MAX {
        let want = Activation::relu(zp);
        let out = exec_scalar(&l, &[u32::from(zp as u8)], &format!("{label} relu zp={zp}"));
        assert_eq!(
            (out[0] as u8 as i8, out[1] as u8 as i8),
            (want.min, want.max),
            "{label} zp={zp}"
        );
    }

    let l_cb =
        recant_lift::lift(&pid_quant_ret_ir::relu_const_base_ir(ir), &sym).expect("const-base");
    assert_eq!(
        (&l.module, &prog),
        (&l_cb.module, &pisa_prog(&l_cb)),
        "{label} const-base parity"
    );

    let l_req = recant_lift::lift(ir, &pid_quant_ret_ir::requantize_sym(ir)).expect("requantize");
    for &(acc, multiplier, shift, zp) in &[
        (0i32, i32::MAX, 0i32, 0i8),
        (-32, i32::MAX, 0, -12),
        (32, i32::MAX, 0, 12),
        (-500, 1 << 30, 2, -128),
        (500, 1 << 30, 2, 127),
        (1234, 1_518_500_250, -3, -40),
        (-1234, 1_518_500_250, -3, 40),
    ] {
        let act = exec_scalar(&l, &[u32::from(zp as u8)], &format!("{label} chain relu"));
        let req = exec_scalar(
            &l_req,
            &[
                acc as u32,
                multiplier as u32,
                shift as u32,
                u32::from(zp as u8),
                act[0],
                act[1],
            ],
            &format!("{label} chain requantize"),
        );
        let want = requantize(acc, Requant { multiplier, shift }, zp, Activation::relu(zp));
        assert_eq!(req[0] as u8 as i8, want, "{label} chain requantize");
    }
    (l, prog)
}

#[test]
fn pid_quant_ret_lifts_and_matches_native_across_dbg0_and_dbg2() {
    let (ir0, ir2) = (whole_dbg0(), whole_dbg2());
    let ((i0, ip0), (i2, ip2)) = (check_integrator("dbg0", ir0), check_integrator("dbg2", ir2));
    assert_eq!(
        (&i0.module, &ip0),
        (&i2.module, &ip2),
        "integrator dbg0/dbg2"
    );
    let ((r0, rp0), (r2, rp2)) = (check_reset("dbg0", ir0), check_reset("dbg2", ir2));
    assert_eq!((&r0.module, &rp0), (&r2.module, &rp2), "reset dbg0/dbg2");
    let ((q0, qp0), (q2, qp2)) = (check_relu("dbg0", ir0), check_relu("dbg2", ir2));
    assert_eq!((&q0.module, &qp0), (&q2.module, &qp2), "relu dbg0/dbg2");
    check_closed_loop_pid("dbg0", ir0);
    check_closed_loop_pid("dbg2", ir2);
}

#[test]
fn computed_two64_ret_i64_and_low64_guard() {
    let l = recant_lift::lift(
        pid_quant_ret_ir::computed_ret_i64_ir(),
        COMPUTED_RET_I64_SYM,
    )
    .expect("add_i64_ret lifts");
    assert_eq!(
        (&l.inputs[..], &l.out_widths[..]),
        (&[32, 32, 32, 32][..], &[32, 32][..])
    );
    for (a, b) in [
        (0i64, 0i64),
        (u32::MAX as i64, 1),
        (-1, 1),
        (i64::MAX, 1),
        (i64::MIN, -1),
        (
            0x0123_4567_89ab_cdef_u64 as i64,
            0xfedc_ba98_7654_3211_u64 as i64,
        ),
    ] {
        let want = a.wrapping_add(b) as u64;
        let out = exec_scalar(
            &l,
            &[
                (a as u64) as u32,
                ((a as u64) >> 32) as u32,
                (b as u64) as u32,
                ((b as u64) >> 32) as u32,
            ],
            &format!("add_i64_ret {a:#x}+{b:#x}"),
        );
        assert_eq!(out, [want as u32, (want >> 32) as u32]);
    }
    let f = recant_lift::llvm::Function {
        name: "ret64_guard".into(),
        line: 1,
        params: vec![("x".into(), 32)],
        rets: vec![64],
        blocks: Vec::new(),
        instructions: 0,
        panics: Vec::new(),
        slices: Vec::new(),
        memory: None,
        wide: false,
    };
    let err = recant_lift::low64::check(&f)
        .expect_err("low64 refuses ret i64")
        .to_string();
    assert!(err.contains("a 64-bit return word"), "{err}");
}

#[test]
fn pid_quant_ret_near_misses_refused_and_mutants_disagree() {
    let ir = whole_dbg0();
    let misses = pid_quant_ret_near::near_misses(ir);
    assert_eq!(misses.len(), 36);
    let mut bad = Vec::new();
    for nm in &misses {
        match recant_lift::lift(&nm.ir, &nm.sym) {
            Ok(_) => bad.push(format!("lifter ACCEPTED `{}`", nm.what)),
            Err(e) if nm.mode == Mode::Whole && !e.to_string().contains(nm.lifter) => {
                bad.push(format!(
                    "lifter `{}`: want `{}` got `{e}`",
                    nm.what, nm.lifter
                ));
            }
            Err(_) => {}
        }
        if nm.mode == Mode::TwoWord {
            match recant_lift::two64::read(&nm.ir, &nm.sym) {
                Ok(_) => bad.push(format!("two64 ACCEPTED `{}`", nm.what)),
                Err(e) if !e.to_string().contains(nm.lifter) => {
                    bad.push(format!(
                        "two64 `{}`: want `{}` got `{e}`",
                        nm.what, nm.lifter
                    ));
                }
                Err(_) => {}
            }
        }
    }
    assert!(bad.is_empty(), "near-miss mismatches:\n{}", bad.join("\n"));

    let muts = pid_quant_ret_ir::mutants(ir);
    assert_eq!(muts.len(), 10);
    for m in &muts {
        let l = recant_lift::lift(&m.ir, &m.sym)
            .unwrap_or_else(|e| panic!("mutant `{}` must lift: {e}", m.what));
        match m.target {
            TargetFn::Integrator => {
                let mem = [
                    0x1111_2222,
                    0x3333_4444,
                    0x5555_6666,
                    0x7777_8888,
                    0,
                    0,
                    0,
                    0,
                ];
                let (out, _) = exec_mem(&l, &[], &mem, m.what);
                assert_ne!(out, [mem[0], mem[1]], "mutant `{}` must disagree", m.what);
            }
            TargetFn::Reset => {
                let mut mem = [0u32; 16];
                (mem[0], mem[2], mem[12], mem[13]) = (0xaaaa_bbbb, 0xcccc_dddd, 1, 0x4321);
                let (_, end_mem) = exec_mem(&l, &[], &mem, m.what);
                let mut want = mem;
                (want[0], want[2], want[12]) = (0, 0, 0);
                assert_ne!(end_mem, want, "mutant `{}` must disagree", m.what);
            }
            TargetFn::Relu => {
                let zp = u32::from((-12i8) as u8);
                assert_ne!(
                    exec_scalar(&l, &[zp], m.what),
                    [zp, 127],
                    "mutant `{}`",
                    m.what
                );
            }
        }
    }
}
