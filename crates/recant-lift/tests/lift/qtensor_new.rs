//! Real-IR lift, execution, native parity, near-miss, and semantic mutant
//! tests for untouched production `recant_workloads::qconv::QTensor::new` on
//! RV32IM (#1340).

use crate::{key_gen_ir, qtensor_new_ir};

use recant_backend::exec::Outcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::Lifted;
use recant_lift::wrap::FUEL;
use recant_mir::interp::run;
use recant_mir::ir::Dir;
use recant_workloads::qconv::QTensor;

fn whole_dbg0() -> &'static str {
    key_gen_ir::ir(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn whole_dbg2() -> &'static str {
    qtensor_new_ir::whole_dbg2(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

/// Run lifted `QTensor::new` on R-MIR and compiled PISA-T (forward & backward)
/// and return the 8 result words `[data0, data1, data2, shape0, shape1, shape2,
/// shape3, zero_point]`.
fn exec_new(
    l: &Lifted,
    shape: [u32; 4],
    data_words: [u32; 3],
    zero_point: i8,
    label: &str,
) -> [u32; 8] {
    let w = l
        .memory
        .as_ref()
        .expect("QTensor::new reads shape and data from memory");
    let c = recant_mir::wf::check(&w.module).expect("checked");
    let b = recant_backend::compile_mem(&c, w.msize()).expect("compiles");
    let args = [u32::from(zero_point as u8)];
    let mem = [
        shape[0],
        shape[1],
        shape[2],
        shape[3],
        data_words[0],
        data_words[1],
        data_words[2],
    ];
    let mut start = w.store(l, &args);
    start.extend_from_slice(&mem);

    let got = run(&c, Dir::Forward, FUEL, 64, &start)
        .unwrap_or_else(|e| panic!("{label} fwd interp: {e:?}"));
    assert_eq!(
        run(&c, Dir::Backward, FUEL, 64, &got),
        Ok(start.clone()),
        "{label} bwd interp"
    );
    assert_eq!(
        &got[got.len() - 7..],
        &mem,
        "{label} read-only shape/data memory modified"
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
    let mut out = [0u32; 8];
    for (dst, &idx) in out.iter_mut().zip(&l.outputs) {
        *dst = got[idx];
    }
    out
}

#[test]
fn qtensor_new_lifts_and_matches_native_across_dbg0_and_dbg2() {
    let cases: [([usize; 4], [u32; 2], i8); 8] = [
        ([1, 1, 1, 1], [1, 0x1000_0004], 0),
        ([2, 3, 4, 5], [120, 0x2000_0100], -128),
        ([1, 8, 8, 3], [256, 0x3000_0040], 127),
        ([0, 4, 4, 3], [0, 0x0000_0001], -1),
        ([3, 1, 5, 2], [64, 0xdead_beef], 42),
        ([1, 2, 2, 1], [4, 0x0000_0010], -55),
        ([4, 2, 1, 3], [32, 0xcafe_babe], 1),
        ([2, 2, 2, 2], [16, 0x1234_5678], -127),
    ];

    for (label, ir) in [("whole dbg0", whole_dbg0()), ("whole dbg2", whole_dbg2())] {
        let sym = qtensor_new_ir::qtensor_new(ir);
        let l = recant_lift::lift(ir, &sym).unwrap_or_else(|e| panic!("{label}: {e}"));
        assert_eq!(l.inputs, [8, 32, 32, 32, 32, 32, 32, 32], "{label} inputs");
        assert_eq!(
            l.out_widths,
            [32, 32, 32, 32, 32, 32, 32, 8],
            "{label} out_widths"
        );
        assert_eq!(
            l.panics.len(),
            1,
            "{label}: one guarded assert_eq! panic precondition"
        );
        assert!(
            l.panics[0].callee.contains("13assert_failed"),
            "{label}: {:?}",
            l.panics[0].callee
        );
        let w = l.memory.as_ref().expect("memory wrapper");
        assert_eq!(w.msize(), 7, "{label}: 4 shape + 3 data words");
        assert_eq!(w.memory.words.len(), 7, "{label}: 7 memory words");
        assert_eq!(
            w.memory.words.iter().filter(|x| x.stored).count(),
            0,
            "{label}: read-only memory"
        );
        let c = recant_mir::wf::check(&w.module).expect("checked");
        assert_eq!(
            recant_mir::park::check(&c),
            Ok(()),
            "{label}: 0 Burn / park check"
        );

        for (shape_u, [opaque0, opaque1], zp) in cases {
            let n: usize = shape_u.iter().product();
            let native = QTensor::new(shape_u, vec![0i8; n], zp);
            let shape32 = [
                shape_u[0] as u32,
                shape_u[1] as u32,
                shape_u[2] as u32,
                shape_u[3] as u32,
            ];
            let data_words = [opaque0, opaque1, n as u32];
            let got = exec_new(&l, shape32, data_words, zp, label);
            assert_eq!(got[0], opaque0, "{label}: data word 0");
            assert_eq!(got[1], opaque1, "{label}: data word 1");
            assert_eq!(got[2], native.data.len() as u32, "{label}: data len");
            assert_eq!(
                [got[3], got[4], got[5], got[6]],
                [
                    native.shape[0] as u32,
                    native.shape[1] as u32,
                    native.shape[2] as u32,
                    native.shape[3] as u32,
                ],
                "{label}: shape"
            );
            assert_eq!(got[7], u32::from(native.zero_point as u8), "{label}: zp");
        }

        // Verify native `QTensor::new` panics when `data.len() != product(shape)`.
        let panicked = std::panic::catch_unwind(|| QTensor::new([2, 3, 4, 5], vec![0i8; 119], 0));
        assert!(panicked.is_err(), "{label}: native must panic on mismatch");
    }
}

#[test]
fn qtensor_new_near_misses_are_refused_and_mutants_disagree() {
    let ir = whole_dbg0();
    let sym = qtensor_new_ir::qtensor_new(ir);
    let orig = recant_lift::lift(ir, &sym).expect("orig lifts");

    let misses = qtensor_new_ir::near_misses(ir);
    assert_eq!(misses.len(), 16);
    for m in &misses {
        let e = recant_lift::lift(&m.ir, &sym)
            .expect_err(&format!("near miss `{}` must be refused", m.what));
        let msg = e.to_string();
        assert!(
            msg.contains(m.lifter),
            "near miss `{}`: expected `{}` in `{msg}`",
            m.what,
            m.lifter
        );
    }

    let muts = qtensor_new_ir::mutants(ir);
    assert_eq!(muts.len(), 4);
    let shape = [2, 3, 4, 5];
    let data_words = [128, 0x2000_0100, 120];
    let zp = -7i8;
    let base = exec_new(&orig, shape, data_words, zp, "orig");
    for m in &muts {
        let l = recant_lift::lift(&m.ir, &sym)
            .unwrap_or_else(|e| panic!("mutant `{}` must lift: {e}", m.what));
        if m.changes_output {
            let got = exec_new(&l, shape, data_words, zp, m.what);
            assert_ne!(got, base, "output mutant `{}` must disagree", m.what);
        } else {
            assert_ne!(
                l.panics, orig.panics,
                "panic-guard mutant `{}` must alter precondition",
                m.what
            );
        }
    }
}
