//! Real-IR lift, forward/backward R-MIR + compiled PISA-T execution, native
//! parity, and refusal tests for `aarch64-unknown-linux-gnu` across
//! `recant-workloads` kernels (#1129).

use crate::{aarch64_ir, key_gen_ir};
use aarch64_ir::{TARGET, compile_workloads, find_symbol, target_refusals};
use recant_backend::exec::Outcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::Lifted;
use recant_lift::target::Target;
use recant_lift::wrap::FUEL;
use recant_mir::interp::run;
use recant_mir::ir::Dir;
use recant_workloads::pid::{GainsQ16, PidQ15};
use recant_workloads::{crc32, poly1305, sha256, wavelet};

fn ir_for(debuginfo: u8) -> &'static str {
    static D0: recant_meter::Once<String> = recant_meter::Once::new();
    static D2: recant_meter::Once<String> = recant_meter::Once::new();
    let slot = if debuginfo == 0 { &D0 } else { &D2 };
    slot.get_or_init(|| {
        compile_workloads(
            env!("CARGO_MANIFEST_DIR"),
            env!("CARGO_TARGET_TMPDIR"),
            debuginfo,
        )
    })
}

fn check_pure(l: &Lifted, args: &[u32], want: &[u32], label: &str) {
    assert!(l.memory.is_none(), "{label} should be pure");
    let c = l.checked().expect("checked");
    let b = recant_backend::compile(&c).expect("compiles");
    let start = l.store(args);
    let got =
        run(&c, Dir::Forward, FUEL, 64, &start).unwrap_or_else(|e| panic!("{label} fwd: {e:?}"));
    let outs: Vec<u32> = l.outputs.iter().map(|&i| got[i]).collect();
    assert_eq!(outs.as_slice(), want, "{label}");
    assert_eq!(
        run(&c, Dir::Backward, FUEL, 64, &got),
        Ok(start.clone()),
        "{label} bwd"
    );
    for (from, to, dir) in [
        (&start, &got, EmuDir::Forward),
        (&got, &start, EmuDir::Backward),
    ] {
        match b.run(b.load(from, dir), 10_000_000) {
            Outcome::Done(m) => assert_eq!(&m, to, "{label} emu {dir:?}"),
            o => panic!("{label} emu {dir:?}: {o:?}"),
        }
    }
}

fn check_mem_roundtrip(l: &Lifted, args: &[u32], mem: &[u32], label: &str) -> Vec<u32> {
    let w = l.memory.as_ref().expect("uses memory");
    let msize = w.msize();
    let c = recant_mir::wf::check(&w.module).expect("checked");
    let b = recant_backend::compile_mem(&c, msize).expect("compiles");
    let mut start = w.store(l, args);
    start.extend_from_slice(mem);
    let got =
        run(&c, Dir::Forward, FUEL, 64, &start).unwrap_or_else(|e| panic!("{label} fwd: {e:?}"));
    assert_eq!(
        run(&c, Dir::Backward, FUEL, 64, &got),
        Ok(start.clone()),
        "{label} bwd"
    );
    for (from, to, dir) in [
        (&start, &got, EmuDir::Forward),
        (&got, &start, EmuDir::Backward),
    ] {
        match b.run(b.load(from, dir), 20_000_000) {
            Outcome::Done(m) => assert_eq!(&m, to, "{label} emu {dir:?}"),
            o => panic!("{label} emu {dir:?}: {o:?}"),
        }
    }
    got
}

fn check_crc32(ir: &str, label: &str) {
    let sym = find_symbol(ir, "crc32", "update_byte");
    let sliced = key_gen_ir::slice(ir, &[sym.as_str()]);
    let l = recant_lift::lift(&sliced, &sym).unwrap_or_else(|e| panic!("{label} crc32: {e}"));
    for &(crc, byte) in &[(0u32, 0x00u8), (0xFFFF_FFFF, 0x31), (0x1234_5678, 0xA5)] {
        let want = crc32::update_byte(crc, byte);
        check_pure(&l, &[crc, u32::from(byte)], &[want], label);
    }
}

fn check_wavelet(ir: &str, label: &str) {
    let sym = find_symbol(ir, "wavelet", "haar_step_int");
    let sliced = key_gen_ir::slice(ir, &[sym.as_str()]);
    let l = recant_lift::lift(&sliced, &sym).unwrap_or_else(|e| panic!("{label} wavelet: {e}"));
    for &(even, odd) in &[(0i32, 0i32), (100, 42), (-100, 42), (123_456, -789_012)] {
        let (s, d) = wavelet::haar_step_int(even, odd);
        check_pure(&l, &[even as u32, odd as u32], &[s as u32, d as u32], label);
    }
}

fn check_pid(ir: &str, label: &str) {
    let sym = find_symbol(ir, "pid", "PidQ15::step");
    let sliced = key_gen_ir::slice(ir, &[sym.as_str()]);
    let l = recant_lift::lift(&sliced, &sym).unwrap_or_else(|e| panic!("{label} pid: {e}"));
    let gains = GainsQ16 {
        kp: 98_304,
        ki: 32_768,
        kd: 16_384,
    };
    let mut native = PidQ15::new(gains, -16_000, 16_000);
    let mut mem = vec![0u32; 16];
    mem[4] = gains.kp as u32;
    mem[6] = gains.ki as u32;
    mem[8] = gains.kd as u32;
    mem[10] = u32::from((-16_000i16) as u16);
    mem[11] = u32::from(16_000u16);
    let want = native.step(10_000, 2_000);
    let got = check_mem_roundtrip(
        &l,
        &[u32::from(10_000u16), u32::from(2_000u16)],
        &mem,
        label,
    );
    assert_eq!(got[l.outputs[0]] as u16 as i16, want, "{label} pid u");
    let gmem = &got[got.len() - 16..];
    let got_integ = ((u64::from(gmem[2]) << 32) | u64::from(gmem[0])) as i64;
    assert_eq!(got_integ, native.integrator(), "{label} pid integ");
}

fn check_poly1305(ir: &str, label: &str) {
    let sym = find_symbol(ir, "poly1305", "carry");
    let sliced = key_gen_ir::slice(ir, &[sym.as_str()]);
    let l = recant_lift::lift(&sliced, &sym).unwrap_or_else(|e| panic!("{label} poly1305: {e}"));
    let w = l.memory.as_ref().expect("poly1305 uses memory");
    let limbs: [u64; 5] = [
        0x0000_ffff_ffff_ffff,
        0x0000_1234_5678_9abc,
        0x0000_00ff_ffff_ffff,
        0x0000_0fed_cba9_8765,
        0x0000_0003_ffff_ffff,
    ];
    let mut want = limbs;
    poly1305::carry(&mut want);
    let mut mem = vec![0u32; w.msize() as usize];
    for (i, &v) in limbs.iter().enumerate() {
        mem[2 * i] = v as u32;
        mem[2 * i + 1] = (v >> 32) as u32;
    }
    let got = check_mem_roundtrip(&l, &[], &mem, label);
    let gmem = &got[got.len() - w.msize() as usize..];
    let got_limbs: Vec<u64> = (0..5)
        .map(|i| u64::from(gmem[2 * i]) | (u64::from(gmem[2 * i + 1]) << 32))
        .collect();
    assert_eq!(got_limbs.as_slice(), &want, "{label} poly1305");
}

fn check_sha256(ir: &str, label: &str) {
    let sym = find_symbol(ir, "sha256", "round");
    let sliced = key_gen_ir::slice(ir, &[sym.as_str()]);
    let l = recant_lift::lift(&sliced, &sym).unwrap_or_else(|e| panic!("{label} sha256: {e}"));
    let w = l.memory.as_ref().expect("sha256 uses memory");
    let state = [
        0x6a09_e667u32,
        0xbb67_ae85,
        0x3c6e_f372,
        0xa54f_f53a,
        0x510e_527f,
        0x9b05_688c,
        0x1f83_d9ab,
        0x5be0_cd19,
    ];
    let kw = 0x428a_2f98u32;
    let mut want = state;
    sha256::round(&mut want, kw);
    let mut mem = vec![0u32; w.msize() as usize];
    mem[..8].copy_from_slice(&state);
    let got = check_mem_roundtrip(&l, &[kw], &mem, label);
    let gmem = &got[got.len() - w.msize() as usize..];
    assert_eq!(&gmem[..8], &want, "{label} sha256");
}

fn check_iir_unrolled_absent_and_64bit_refused(ir: &str, label: &str) {
    let sym = find_symbol(ir, "iir", "CascadeQ14::push");
    let sliced = key_gen_ir::slice(ir, &[sym.as_str()]);
    assert!(
        !sliced.contains("bb8.epil.preheader") && !sliced.contains("xtraiter"),
        "{label}: expected CascadeQ14::push not to be unrolled on aarch64"
    );
    assert!(
        recant_lift::lift(&sliced, &sym).is_err(),
        "{label}: expected 64-bit refusal for CascadeQ14::push"
    );
}

#[test]
fn aarch64_target_metadata_matches_rustc() {
    assert_eq!(Target::of_rustc(TARGET), Some(Target::Aarch64));
    assert_eq!(
        Target::of_layout(
            "e-m:e-p270:32:32-p271:32:32-p272:64:64-i8:8:32-i16:16:32-i64:64-i128:128-n32:64-S128-Fn32"
        ),
        Some(Target::Aarch64)
    );
    assert!(Target::Aarch64.accepts_triple("aarch64-unknown-linux-gnu"));
    assert!(!Target::Aarch64.accepts_triple("x86_64-unknown-linux-gnu"));
    assert_eq!(Target::Aarch64.index(), "i64");
    assert_eq!(Target::Aarch64.index_bits(), 64);
    assert_eq!(Target::Aarch64.memcpy(), "llvm.memcpy.p0.p0.i64");
    assert_eq!(Target::Aarch64.memset(), "llvm.memset.p0.i64");
}

#[test]
fn aarch64_workloads_lift_and_match_native_forward_and_backward() {
    for dbg in [0u8, 2] {
        let ir = ir_for(dbg);
        let label = format!("{TARGET}-d{dbg}");
        check_crc32(ir, &label);
        check_wavelet(ir, &label);
        check_pid(ir, &label);
        check_poly1305(ir, &label);
        check_sha256(ir, &label);
        check_iir_unrolled_absent_and_64bit_refused(ir, &label);
    }
}

#[test]
fn aarch64_refuses_bad_headers_attrs_and_cross_target_ir() {
    let ir = ir_for(0);
    let crc = find_symbol(ir, "crc32", "update_byte");
    let pid = find_symbol(ir, "pid", "PidQ15::step");
    for (what, sym, mutated) in target_refusals(ir, &crc, &pid) {
        let res = recant_lift::lift(&mutated, &sym);
        assert!(res.is_err(), "expected lifter refusal for {what}");
    }
}
