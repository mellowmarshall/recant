//! Real-IR lift, execution, native parity, near-miss, and semantic mutant
//! tests for untouched production
//! `recant_workloads::qgemm::Lcg::{next_u32, next_i16, next_i8}` on RV32IM
//! (#1368).

use crate::arrays::{check, wrapped};
use crate::support::words;
use crate::{key_gen_ir, qgemm_lcg_ir};
use recant_lift::Lifted;
use recant_lift::wrap::FUEL;
use recant_mir::interp::run;
use recant_mir::ir::Dir;
use recant_workloads::qgemm::Lcg;

fn whole_dbg0() -> &'static str {
    key_gen_ir::ir(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn whole_dbg2() -> &'static str {
    qgemm_lcg_ir::whole_dbg2(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn native_step(method: &str, seed: u32) -> (u32, u32) {
    let mut lcg = Lcg(seed);
    let ret = match method {
        "next_u32" => lcg.next_u32(),
        "next_i16" => u32::from(lcg.next_i16() as u16),
        "next_i8" => u32::from(lcg.next_i8() as u8),
        other => unreachable!("{other}"),
    };
    (ret, lcg.0)
}

fn forward_pair(l: &Lifted, seed: u32) -> (u32, u32) {
    let w = wrapped(l);
    let c = recant_mir::wf::check(&w.module).expect("checked");
    let mut start = w.store(l, &[]);
    start.push(seed);
    let end = run(&c, Dir::Forward, FUEL, 64, &start).expect("forward runs");
    (end[l.outputs[0]], end[w.module.vars.len()])
}

#[test]
fn qgemm_lcg_lifts_and_matches_native_across_dbg0_and_dbg2() {
    let mut seeds = vec![
        0u32,
        1,
        2,
        84, // `recant_workloads::qgemm::TILE` seed
        0x7fff_ffff,
        0x8000_0000,
        0x8000_0001,
        0xffff_fffe,
        0xffff_ffff,
        0xdead_beef,
        0x1234_5678,
        1_664_525,
        1_013_904_223,
    ];
    seeds.extend(words(64, 1368));

    let shapes: [(&str, u32); 3] = [("next_u32", 32), ("next_i16", 16), ("next_i8", 8)];

    for (label, ir) in [("whole dbg0", whole_dbg0()), ("whole dbg2", whole_dbg2())] {
        for (method, ret_w) in shapes {
            let sym = qgemm_lcg_ir::lcg_method(ir, method);
            let l = recant_lift::lift(ir, &sym).unwrap_or_else(|e| panic!("{label} {method}: {e}"));
            assert_eq!(l.inputs, [32], "{label} {method} inputs");
            assert_eq!(l.out_widths, [ret_w, 32], "{label} {method} out_widths");
            assert!(l.panics.is_empty(), "{label} {method} panics");
            let w = wrapped(&l);
            assert_eq!(w.msize(), 1, "{label} {method} msize");
            assert_eq!(w.memory.words.len(), 1, "{label} {method} word count");
            assert!(w.memory.words[0].stored, "{label} {method} word stored");
            let c = recant_mir::wf::check(&w.module).expect("checked");
            assert_eq!(
                recant_mir::park::check(&c),
                Ok(()),
                "{label} {method}: 0 Burn / park check"
            );

            for &seed in &seeds {
                let (ret, stored) = native_step(method, seed);
                check(&l, &[], &[seed], &[ret], &[stored]);
            }

            // Chained 16-step sequence from `qgemm::TILE` seed 84.
            let mut cur = 84u32;
            let mut native = Lcg(cur);
            for _ in 0..16 {
                let want_ret = match method {
                    "next_u32" => native.next_u32(),
                    "next_i16" => u32::from(native.next_i16() as u16),
                    "next_i8" => u32::from(native.next_i8() as u8),
                    _ => unreachable!(),
                };
                check(&l, &[], &[cur], &[want_ret], &[native.0]);
                cur = native.0;
            }
        }
    }
}

#[test]
fn qgemm_lcg_near_misses_are_refused_and_mutants_disagree() {
    let ir = whole_dbg0();

    let misses = qgemm_lcg_ir::near_misses(ir);
    assert_eq!(misses.len(), 24);
    for m in &misses {
        let sym = qgemm_lcg_ir::lcg_method(ir, m.method);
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

    let muts = qgemm_lcg_ir::mutants(ir);
    assert_eq!(muts.len(), 6);
    let probe_seeds = [0u32, 1, 84, 0x8000_0000, 0xdead_beef, 0xffff_ffff];
    for m in &muts {
        let sym = qgemm_lcg_ir::lcg_method(ir, m.method);
        let orig = recant_lift::lift(ir, &sym).expect("orig lifts");
        let l = recant_lift::lift(&m.ir, &sym)
            .unwrap_or_else(|e| panic!("mutant `{}` must lift: {e}", m.what));
        assert_eq!(
            (&l.inputs, &l.out_widths),
            (&orig.inputs, &orig.out_widths),
            "mutant `{}` keeps shape",
            m.what
        );
        let differs = probe_seeds.iter().any(|&seed| {
            let want = native_step(m.method, seed);
            let got = forward_pair(&l, seed);
            check(&l, &[], &[seed], &[got.0], &[got.1]);
            got != want
        });
        assert!(differs, "mutant `{}` must disagree with native Lcg", m.what);
    }
}
