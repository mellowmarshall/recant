//! `poly1305::limbs` (#1011, slice S3 of #962) on its real program, the
//! RV32IM IR of the whole `recant-workloads` library: its `u128` argument
//! read as four words, its `lshr i128` by 52, 78 and 104 and its `trunc`
//! to `i64` as 32-bit lines, its `i64` limbs as two words, the `[40 x i8]`
//! return slot written as five `store i64`. The lifted program runs
//! forward and backward on R-MIR and PISA-T bit-exact against the native
//! function on RFC 8439 §2.5.2's `r` and its three blocks, `0` and
//! `2^128 - 1` with each `top` from 0 to 3, and the 26-bit limb ends; the
//! one-line near misses are refused by name, and each IR mutant lifts to
//! a program the inputs catch. recant-smt's twin proves the program for
//! all inputs.

use crate::limbs_ir;
use recant_backend::exec::Outcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::Lifted;
use recant_lift::wrap::FUEL;
use recant_mir::interp::run;
use recant_mir::ir::Dir;
use recant_workloads::poly1305;

/// RFC 8439 §2.5.2's key.
const KEY: &str = "85d6be7857556d337f4452fe42d506a80103808afb0db2fd4abff6af4149f51b";
/// RFC 8439 §2.5.2's message.
const MSG: &[u8] = b"Cryptographic Forum Research Group";

/// RFC 8439 §2.5.2's calls of `limbs`: the clamped `r` (`top` 0), then
/// each block with its byte `0x01` past its end (`top` 1, 1, 0).
fn rfc_calls() -> Vec<(u128, u64)> {
    let key: Vec<u8> = (0..64)
        .step_by(2)
        .map(|i| u8::from_str_radix(&KEY[i..i + 2], 16).expect("hex"))
        .collect();
    let mut out = vec![(poly1305::clamp_r(key[..16].try_into().expect("16")), 0)];
    for block in MSG.chunks(16) {
        let mut b = [0u8; 17];
        b[..block.len()].copy_from_slice(block);
        b[block.len()] = 1;
        let v = u128::from_le_bytes(b[..16].try_into().expect("16"));
        out.push((v, u64::from(b[16])));
    }
    out
}

/// The inputs: RFC 8439 §2.5.2's calls; `0` and `2^128 - 1` with each
/// `top` from 0 to 3; each 26-bit limb's ends (all ones in one limb, the
/// bits below and at each limb's start).
fn cases() -> Vec<(u128, u64)> {
    let mut out = rfc_calls();
    for top in 0..=3 {
        out.extend([(0, top), (u128::MAX, top)]);
    }
    let ones26 = (1u128 << 26) - 1;
    for i in 0..5u32 {
        let s = 26 * i;
        out.push((ones26 << s, u64::from(i % 4)));
        out.push((1 << s, 3 - u64::from(i % 4)));
        if s > 0 {
            out.push(((1 << s) - 1, 1));
        }
    }
    out.push((!(ones26 << 52), 2));
    out
}

fn ir() -> &'static str {
    limbs_ir::ir(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn lifted(ir: &str) -> Lifted {
    recant_lift::lift(ir, &limbs_ir::symbol(ir)).unwrap_or_else(|e| panic!("limbs: {e}"))
}

/// `l` on `(v, top)`: the five limbs from R-MIR forward (the backward run
/// giving back the start) and, when `pisa`, the same run on PISA-T both
/// ways.
fn run_on(l: &Lifted, (v, top): (u128, u64), pisa: bool) -> [u64; 5] {
    assert!(l.memory.is_none(), "`limbs` reads no memory");
    let words: Vec<u32> = (0..4)
        .map(|j| (v >> (32 * j)) as u32)
        .chain([top as u32, (top >> 32) as u32])
        .collect();
    let start = l.store(&words);
    let c = l.checked().expect("checked");
    let end = run(&c, Dir::Forward, FUEL, 64, &start).expect("runs forward");
    assert_eq!(run(&c, Dir::Backward, FUEL, 64, &end), Ok(start.clone()));
    assert_eq!(end[..6], start[..6], "the inputs stay");
    if pisa {
        let p = recant_backend::compile(&c).expect("compiles");
        for (from, to, dir) in [
            (&start[..], &end[..], EmuDir::Forward),
            (&end[..], &start[..], EmuDir::Backward),
        ] {
            match p.run(p.load(from, dir), 1_000_000) {
                Outcome::Done(m) => assert_eq!(m, to, "PISA-T {dir:?}"),
                o => panic!("PISA-T {dir:?}: {o:?}"),
            }
        }
    }
    assert_eq!(l.outputs.len(), 10, "ten result words");
    let word = |k: usize| u64::from(end[l.outputs[k]]);
    std::array::from_fn(|i| word(2 * i) | (word(2 * i + 1) << 32))
}

#[test]
fn limbs_lifts_and_matches_native_forward_and_backward() {
    let l = lifted(ir());
    assert_eq!(l.inputs, [32; 6], "four words of `v`, two of `top`");
    let cases = cases();
    assert_eq!(cases.len(), 4 + 8 + 15);
    for (k, case) in cases.into_iter().enumerate() {
        let want = poly1305::limbs(case.0, case.1);
        assert_eq!(run_on(&l, case, true), want, "case {k}: {case:?}");
    }
}

#[test]
fn limbs_near_misses_are_refused_by_name_by_the_lifter() {
    let ir = ir();
    let sym = limbs_ir::symbol(ir);
    for nm in limbs_ir::near_misses(ir) {
        let e = recant_lift::lift(&nm.ir, &sym)
            .expect_err(nm.what)
            .to_string();
        assert!(e.contains(nm.names), "{}: {e}", nm.what);
    }
}

#[test]
fn limbs_mutants_lift_to_programs_the_inputs_catch() {
    for (what, m) in limbs_ir::mutants(ir()) {
        let l = lifted(&m);
        let caught = cases()
            .into_iter()
            .any(|case| run_on(&l, case, false) != poly1305::limbs(case.0, case.1));
        assert!(caught, "{what}: no input tells it apart");
    }
}
