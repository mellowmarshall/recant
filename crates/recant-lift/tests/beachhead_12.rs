//! Real-IR lift, execution, and near-miss tests for the 6 new beachhead
//! kernels bringing the scorecard to 12/12 workloads (#654):
//!
//! - `poly1305::carry` (`&mut [u64; 5]`, two-word `i64` `lshr` + `and` + `mul`)
//! - `wavelet::haar_step_int`, `wavelet::d4_step1_int`, `wavelet::d4_predict_int`
//! - `sha256::schedule_step`, `sha256::round` (`&mut [u32; 8]`)

#[path = "support/beachhead_12_ir.rs"]
mod beachhead_12_ir;

use beachhead_12_ir::{carry_near_misses, compile_workloads, find_symbol};
use recant_backend::exec::Outcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::wrap::FUEL;
use recant_mir::interp::run;
use recant_mir::ir::Dir;
use recant_workloads::{poly1305, sha256, wavelet};

fn ir_rv32(debuginfo: u8) -> &'static str {
    static IR0: recant_meter::Once<String> = recant_meter::Once::new();
    static IR2: recant_meter::Once<String> = recant_meter::Once::new();
    let slot = match debuginfo {
        0 => &IR0,
        _ => &IR2,
    };
    slot.get_or_init(|| {
        compile_workloads(
            env!("CARGO_MANIFEST_DIR"),
            env!("CARGO_TARGET_TMPDIR"),
            debuginfo,
        )
    })
}

fn run_pure_both(ir: &str, module: &str, func: &str, cases: &[(&[u32], Vec<u32>)]) {
    let sym = find_symbol(ir, module, func);
    let l = recant_lift::lift(ir, &sym).unwrap_or_else(|e| panic!("{module}::{func}: {e}"));
    assert!(l.memory.is_none(), "{module}::{func} should be pure");
    let c = l.checked().expect("checked");
    let b = recant_backend::compile(&c).expect("compiles");

    for (idx, (args, want)) in cases.iter().enumerate() {
        let start = l.store(args);
        let got = run(&c, Dir::Forward, FUEL, 64, &start)
            .unwrap_or_else(|e| panic!("{module}::{func} fwd case {idx}: {e:?}"));
        let outs: Vec<u32> = l.outputs.iter().map(|&i| got[i]).collect();
        assert_eq!(&outs, want, "{module}::{func} case {idx}");
        assert_eq!(
            run(&c, Dir::Backward, FUEL, 64, &got),
            Ok(start.clone()),
            "{module}::{func} bwd case {idx}"
        );
        for (from, to, dir) in [
            (&start, &got, EmuDir::Forward),
            (&got, &start, EmuDir::Backward),
        ] {
            match b.run(b.load(from, dir), 10_000_000) {
                Outcome::Done(m) => assert_eq!(&m, to, "{module}::{func} emu {dir:?} case {idx}"),
                o => panic!("{module}::{func} emu {dir:?} case {idx}: {o:?}"),
            }
        }
    }
}

#[test]
fn poly1305_carry_lifts_and_matches_native_forward_and_backward() {
    let ir = ir_rv32(0);
    let sym = find_symbol(ir, "poly1305", "carry");
    let l = recant_lift::lift(ir, &sym).unwrap_or_else(|e| panic!("poly1305::carry: {e}"));
    let w = l.memory.as_ref().expect("poly1305::carry uses memory");
    let msize = w.msize();
    let mwords = msize as usize;
    let c = recant_mir::wf::check(&w.module).expect("checked");
    let b = recant_backend::compile_mem(&c, msize).expect("compiles");

    let cases: [[u64; 5]; 4] = [
        [0, 0, 0, 0, 0],
        [1 << 26, 0, 0, 0, 1 << 26],
        [
            0x0000_ffff_ffff_ffff,
            0x0000_1234_5678_9abc,
            0x0000_00ff_ffff_ffff,
            0x0000_0fed_cba9_8765,
            0x0000_0003_ffff_ffff,
        ],
        [
            (1u64 << 48) - 1,
            (1u64 << 48) - 1,
            (1u64 << 48) - 1,
            (1u64 << 48) - 1,
            (1u64 << 48) - 1,
        ],
    ];
    for (idx, limbs) in cases.iter().enumerate() {
        let mut want = *limbs;
        poly1305::carry(&mut want);

        let mut mem = vec![0u32; mwords];
        for (i, &v) in limbs.iter().enumerate() {
            mem[2 * i] = v as u32;
            mem[2 * i + 1] = (v >> 32) as u32;
        }
        let mut start = w.store(&l, &[]);
        start.extend_from_slice(&mem);

        let got = run(&c, Dir::Forward, FUEL, 64, &start)
            .unwrap_or_else(|e| panic!("poly1305::carry fwd case={idx}: {e:?}"));
        let got_mem = &got[got.len() - mwords..];
        let mut got_limbs = [0u64; 5];
        for i in 0..5 {
            got_limbs[i] = u64::from(got_mem[2 * i]) | (u64::from(got_mem[2 * i + 1]) << 32);
        }
        assert_eq!(got_limbs, want, "poly1305::carry case={idx}");
        assert_eq!(
            run(&c, Dir::Backward, FUEL, 64, &got),
            Ok(start.clone()),
            "poly1305::carry bwd case={idx}"
        );
        for (from, to, dir) in [
            (&start, &got, EmuDir::Forward),
            (&got, &start, EmuDir::Backward),
        ] {
            match b.run(b.load(from, dir), 10_000_000) {
                Outcome::Done(m) => assert_eq!(&m, to, "poly1305::carry emu {dir:?} case={idx}"),
                o => panic!("poly1305::carry emu {dir:?} case={idx}: {o:?}"),
            }
        }
    }
}

#[test]
fn wavelet_kernels_lift_and_match_native_forward_and_backward() {
    let ir = ir_rv32(0);

    let haar_inputs = [
        (0i32, 0i32),
        (100, 42),
        (-100, 42),
        (1 << 24, -(1 << 24)),
        (-(1 << 24), 1 << 24),
        (123_456, -789_012),
    ];
    let haar_cases: Vec<([u32; 2], Vec<u32>)> = haar_inputs
        .iter()
        .map(|&(e, o)| {
            let (s, d) = wavelet::haar_step_int(e, o);
            ([e as u32, o as u32], vec![s as u32, d as u32])
        })
        .collect();
    let haar_refs: Vec<(&[u32], Vec<u32>)> = haar_cases
        .iter()
        .map(|(a, w)| (a.as_slice(), w.clone()))
        .collect();
    run_pure_both(ir, "wavelet", "haar_step_int", &haar_refs);

    let d4_step1_cases: Vec<([u32; 2], Vec<u32>)> = haar_inputs
        .iter()
        .map(|&(e, o)| {
            let s1 = wavelet::d4_step1_int(e, o);
            ([e as u32, o as u32], vec![s1 as u32])
        })
        .collect();
    let d4_step1_refs: Vec<(&[u32], Vec<u32>)> = d4_step1_cases
        .iter()
        .map(|(a, w)| (a.as_slice(), w.clone()))
        .collect();
    run_pure_both(ir, "wavelet", "d4_step1_int", &d4_step1_refs);

    let d4_pred_cases: Vec<([u32; 2], Vec<u32>)> = haar_inputs
        .iter()
        .map(|&(a, b)| {
            let p = wavelet::d4_predict_int(a, b);
            ([a as u32, b as u32], vec![p as u32])
        })
        .collect();
    let d4_pred_refs: Vec<(&[u32], Vec<u32>)> = d4_pred_cases
        .iter()
        .map(|(a, w)| (a.as_slice(), w.clone()))
        .collect();
    run_pure_both(ir, "wavelet", "d4_predict_int", &d4_pred_refs);
}

#[test]
fn sha256_kernels_lift_and_match_native_forward_and_backward() {
    let ir = ir_rv32(0);

    let sched_inputs = [
        [0u32, 0, 0, 0],
        [0x6162_6380, 0, 0, 0x0000_0018],
        [0xdead_beef, 0x1234_5678, 0x9abc_def0, 0xfeed_face],
        [u32::MAX, 0x8000_0001, 0x5555_aaaa, 0x0102_0304],
    ];
    let sched_cases: Vec<([u32; 4], Vec<u32>)> = sched_inputs
        .iter()
        .map(|&a| {
            let out = sha256::schedule_step(a[0], a[1], a[2], a[3]);
            (a, vec![out])
        })
        .collect();
    let sched_refs: Vec<(&[u32], Vec<u32>)> = sched_cases
        .iter()
        .map(|(a, w)| (a.as_slice(), w.clone()))
        .collect();
    run_pure_both(ir, "sha256", "schedule_step", &sched_refs);

    let sym = find_symbol(ir, "sha256", "round");
    let l = recant_lift::lift(ir, &sym).expect("sha256::round lifts");
    let w = l.memory.as_ref().expect("sha256::round uses memory");
    let msize = w.msize();
    let mwords = msize as usize;
    let c = recant_mir::wf::check(&w.module).expect("checked");
    let b = recant_backend::compile_mem(&c, msize).expect("compiles");

    let round_cases: [([u32; 8], u32); 3] = [
        ([0; 8], 0),
        (
            [
                0x6a09_e667,
                0xbb67_ae85,
                0x3c6e_f372,
                0xa54f_f53a,
                0x510e_527f,
                0x9b05_688c,
                0x1f83_d9ab,
                0x5be0_cd19,
            ],
            0x428a_2f98u32.wrapping_add(0x6162_6380),
        ),
        (
            [
                0xffff_ffff,
                0x8000_0000,
                0x7fff_ffff,
                0x0123_4567,
                0x89ab_cdef,
                0xfedc_ba98,
                0x7654_3210,
                0xdead_beef,
            ],
            0xc671_78f2,
        ),
    ];
    for (idx, &(init, kw)) in round_cases.iter().enumerate() {
        let mut want = init;
        sha256::round(&mut want, kw);

        let mut mem = vec![0u32; mwords];
        mem[..8].copy_from_slice(&init);
        let mut start = w.store(&l, &[kw]);
        start.extend_from_slice(&mem);

        let got = run(&c, Dir::Forward, FUEL, 64, &start)
            .unwrap_or_else(|e| panic!("sha256::round fwd case={idx}: {e:?}"));
        let got_mem = &got[got.len() - mwords..];
        assert_eq!(&got_mem[..8], &want, "sha256::round case={idx}");
        assert_eq!(
            run(&c, Dir::Backward, FUEL, 64, &got),
            Ok(start.clone()),
            "sha256::round bwd case={idx}"
        );
        for (from, to, dir) in [
            (&start, &got, EmuDir::Forward),
            (&got, &start, EmuDir::Backward),
        ] {
            match b.run(b.load(from, dir), 10_000_000) {
                Outcome::Done(m) => assert_eq!(&m, to, "sha256::round emu {dir:?} case={idx}"),
                o => panic!("sha256::round emu {dir:?} case={idx}: {o:?}"),
            }
        }
    }
}

#[test]
fn poly1305_carry_near_misses_are_refused_by_name() {
    let ir = ir_rv32(0);
    let sym = find_symbol(ir, "poly1305", "carry");
    let nms = carry_near_misses(ir);
    assert_eq!(nms.len(), 4);
    for nm in nms {
        let err = recant_lift::two64::read(&nm.ir, &sym)
            .expect_err(&format!("expected two64 refusal for `{}`", nm.what))
            .to_string();
        assert!(
            err.contains(nm.lifter),
            "{}: expected {:?} in refusal {:?}",
            nm.what,
            nm.lifter,
            err
        );
        recant_lift::lift(&nm.ir, &sym)
            .expect_err(&format!("expected lift refusal for `{}`", nm.what));
    }
}
