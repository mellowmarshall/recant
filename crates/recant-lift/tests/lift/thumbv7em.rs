//! Real-IR lift, forward/backward R-MIR + compiled PISA-T execution, native
//! parity, and refusal tests for `thumbv7em-none-eabihf` and
//! `thumbv7em-none-eabi` across `recant-workloads` kernels (#2249).

use crate::{iir_push_ir, key_gen_ir, thumbv7em_ir};
use recant_backend::exec::Outcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::Lifted;
use recant_lift::target::Target;
use recant_lift::wrap::FUEL;
use recant_mir::interp::run;
use recant_mir::ir::Dir;
use recant_workloads::pid::{GainsQ16, PidQ15};
use recant_workloads::{crc32, fir, poly1305, sha256, wavelet};
use thumbv7em_ir::{TARGETS, compile_workloads, find_symbol, target_refusals};

fn ir_for(target: &str, debuginfo: u8) -> &'static str {
    static HF0: recant_meter::Once<String> = recant_meter::Once::new();
    static HF2: recant_meter::Once<String> = recant_meter::Once::new();
    static EI0: recant_meter::Once<String> = recant_meter::Once::new();
    static EI2: recant_meter::Once<String> = recant_meter::Once::new();
    let slot = match (target, debuginfo) {
        ("thumbv7em-none-eabihf", 0) => &HF0,
        ("thumbv7em-none-eabihf", _) => &HF2,
        ("thumbv7em-none-eabi", 0) => &EI0,
        _ => &EI2,
    };
    slot.get_or_init(|| {
        compile_workloads(
            env!("CARGO_MANIFEST_DIR"),
            env!("CARGO_TARGET_TMPDIR"),
            target,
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

fn check_fir(ir: &str, label: &str) {
    let sym = find_symbol(ir, "fir", "filter_into");
    let sliced = key_gen_ir::slice(ir, &[sym.as_str()]);
    let caps = [("taps.0", 2u32), ("x.0", 3), ("y.0", 3)];
    let l =
        recant_lift::lift_with(&sliced, &sym, &caps).unwrap_or_else(|e| panic!("{label} fir: {e}"));
    let w = l.memory.as_ref().expect("fir uses memory");
    let taps = [16_384i16, -8_192];
    let x = [1_000i16, -500, 2_000];
    let mut want = [0i16; 3];
    fir::filter_into(&taps, &x, &mut want);
    let mut mem = vec![0u32; w.msize() as usize];
    for (i, &v) in taps.iter().enumerate() {
        mem[w.memory.arrays[0].base as usize + i] = u32::from(v as u16);
    }
    for (i, &v) in x.iter().enumerate() {
        mem[w.memory.arrays[1].base as usize + i] = u32::from(v as u16);
    }
    let got = check_mem_roundtrip(&l, &[2, 3, 3], &mem, label);
    let gmem = &got[got.len() - w.msize() as usize..];
    let y_base = w.memory.arrays[2].base as usize;
    let got_y: Vec<i16> = (0..3).map(|i| gmem[y_base + i] as u16 as i16).collect();
    assert_eq!(got_y.as_slice(), &want, "{label} fir y");
}

fn check_iir_unrolled_refused(ir: &str, label: &str) {
    let sym = iir_push_ir::push_sym(ir);
    let sliced = key_gen_ir::slice(ir, &[sym.as_str()]);
    let info = iir_push_ir::inspect(&sliced, &sym);
    let ro = info.ro_spec();
    let rw = info.rw_spec();
    assert!(
        sliced.contains("bb8.epil.preheader"),
        "{label}: expected LLVM 2x-unrolled epilogue loop in CascadeQ14::push"
    );
    let err = recant_lift::lift_with(&sliced, &sym, &[(&ro, 2), (&rw, 2)])
        .expect_err("expected refusal for LLVM 2x-unrolled CascadeQ14::push")
        .to_string();
    assert!(
        err.contains("field-slice access"),
        "{label}: unexpected iir error: {err}"
    );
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

#[test]
fn thumbv7em_target_metadata_matches_rustc() {
    assert_eq!(
        Target::of_rustc("thumbv7em-none-eabihf"),
        Some(Target::Thumbv7em)
    );
    assert_eq!(
        Target::of_rustc("thumbv7em-none-eabi"),
        Some(Target::Thumbv7em)
    );
    assert_eq!(
        Target::of_layout("e-m:e-p:32:32-Fi8-i64:64-v128:64:128-a:0:32-n32-S64"),
        Some(Target::Thumbv7em)
    );
    assert!(Target::Thumbv7em.accepts_triple("thumbv7em-unknown-none-eabihf"));
    assert!(Target::Thumbv7em.accepts_triple("thumbv7em-unknown-none-eabi"));
    assert!(!Target::Thumbv7em.accepts_triple("riscv32"));
    assert_eq!(Target::Thumbv7em.index(), "i32");
    assert_eq!(Target::Thumbv7em.index_bits(), 32);
    assert_eq!(Target::Thumbv7em.memcpy(), "llvm.memcpy.p0.p0.i32");
    assert_eq!(Target::Thumbv7em.memset(), "llvm.memset.p0.i32");
}

#[test]
fn thumbv7em_workloads_lift_and_match_native_forward_and_backward() {
    for target in TARGETS {
        for dbg in [0u8, 2] {
            let ir = ir_for(target, dbg);
            let label = format!("{target}-d{dbg}");
            check_crc32(ir, &label);
            check_wavelet(ir, &label);
            check_pid(ir, &label);
            check_fir(ir, &label);
            check_poly1305(ir, &label);
            check_sha256(ir, &label);
            check_iir_unrolled_refused(ir, &label);
        }
    }
}

#[test]
fn thumbv7em_refuses_bad_headers_attrs_and_cross_target_ir() {
    let ir = ir_for("thumbv7em-none-eabihf", 0);
    let crc = find_symbol(ir, "crc32", "update_byte");
    let fir = find_symbol(ir, "fir", "filter_into");
    for (what, sym, mutated) in target_refusals(ir, &crc, &fir) {
        let res = if sym == fir {
            recant_lift::lift_with(&mutated, &sym, &[("taps.0", 2), ("x.0", 3), ("y.0", 3)])
        } else {
            recant_lift::lift(&mutated, &sym)
        };
        assert!(res.is_err(), "expected lifter refusal for {what}");
    }
}
