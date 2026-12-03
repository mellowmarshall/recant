//! The four-word `i128` lane (#964) on its real program: the RV32IM IR of
//! `poly1305::clamp_r` lifts, runs forward and backward on R-MIR and
//! PISA-T bit-exact against the native function on every key of
//! [`keys`], its one-line near misses are refused by name, and
//! a wrong mask in the IR (a mutant) lifts to a program the runs catch.

use crate::clamp_r_ir::{self, MASK};
use recant_backend::exec::Outcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::Lifted;
use recant_lift::wrap::FUEL;
use recant_mir::interp::run;
use recant_mir::ir::Dir;
use recant_workloads::poly1305;

fn ir() -> &'static str {
    clamp_r_ir::ir(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

/// The result of lifted `l` on key `r`, run forward and backward on R-MIR
/// and on PISA-T (each backward run giving back the start); the forward
/// R-MIR activation steps and PISA-T instructions, as recant-meter counts
/// them.
fn clamp(l: &Lifted, r: &[u8; 16]) -> (u128, (u64, u64)) {
    let w = l.memory.as_ref().expect("`clamp_r` reads `%r`");
    let c = recant_mir::wf::check(&w.module).expect("checked");
    let p = recant_backend::compile_mem(&c, w.msize()).expect("compiles");
    let mut start = w.store(l, &[]);
    let mut mem = vec![0u32; w.msize() as usize];
    for (k, b) in r.chunks(4).enumerate() {
        mem[k] = u32::from_le_bytes(b.try_into().expect("4 bytes"));
    }
    start.extend_from_slice(&mem);
    let (got, rmir) = recant_meter::measure(|| run(&c, Dir::Forward, FUEL, 64, &start));
    let got = got.expect("forward run");
    assert_eq!(run(&c, Dir::Backward, FUEL, 64, &got), Ok(start.clone()));
    let mut pisa = 0;
    for (from, to, dir) in [
        (&start, &got, EmuDir::Forward),
        (&got, &start, EmuDir::Backward),
    ] {
        let (o, work) = recant_meter::measure(|| p.run(p.load(from, dir), 10_000_000));
        match o {
            Outcome::Done(m) => assert_eq!(&m, to, "PISA-T {dir:?}"),
            o => panic!("PISA-T {dir:?}: {o:?}"),
        }
        if dir == EmuDir::Forward {
            pisa = work.get(recant_meter::Unit::Emu);
        }
    }
    let out = l.outputs.iter().enumerate().fold(0u128, |acc, (k, &o)| {
        let v = w.var(l, o).expect("an output variable");
        acc | (u128::from(got[v]) << (32 * k))
    });
    (out, (rmir.get(recant_meter::Unit::Interp), pisa))
}

/// The keys the runs take: RFC 8439 §2.5.2's r, all zeros, all ones, the
/// bytes the clamp touches (3, 4, 7, 8, 11, 12, 15), each 32-bit limb's
/// lowest and highest bit, and every one of the 128 bits alone.
fn keys() -> Vec<[u8; 16]> {
    let rfc = [
        0x85, 0xd6, 0xbe, 0x78, 0x57, 0x55, 0x6d, 0x33, 0x7f, 0x44, 0x52, 0xfe, 0x42, 0xd5, 0x06,
        0xa8,
    ];
    let mut touched = [0u8; 16];
    for b in [3, 4, 7, 8, 11, 12, 15] {
        touched[b] = 0xff;
    }
    let limb_ends: u128 = (0..4)
        .map(|k| (1u128 << (32 * k)) | (1u128 << (32 * k + 31)))
        .sum();
    let mut out = vec![
        rfc,
        [0; 16],
        [0xff; 16],
        touched,
        limb_ends.to_le_bytes(),
        (!limb_ends).to_le_bytes(),
        MASK.to_le_bytes(),
        (!MASK).to_le_bytes(),
    ];
    out.extend((0..128).map(|b| (1u128 << b).to_le_bytes()));
    out
}

/// RFC 8439 §2.5.2's clamped r, as the RFC prints it.
const RFC_CLAMPED: u128 = 0x0806_d540_0e52_447c_036d_5554_08be_d685;

#[test]
fn clamp_r_lifts_and_matches_native_forward_and_backward() {
    let ir = ir();
    let sym = clamp_r_ir::symbol(ir);
    let l = recant_lift::lift(ir, &sym).unwrap_or_else(|e| panic!("poly1305::clamp_r: {e}"));
    assert_eq!(l.outputs.len(), 4, "four result words");
    assert_eq!(l.memory.as_ref().map(|w| w.memory.words.len()), Some(4));
    let rfc = keys()[0];
    assert_eq!(poly1305::clamp_r(&rfc), RFC_CLAMPED);
    for (idx, r) in keys().iter().enumerate() {
        let (got, _) = clamp(&l, r);
        assert_eq!(got, poly1305::clamp_r(r), "key {idx}: {r:02x?}");
        assert_eq!(got, u128::from_le_bytes(*r) & MASK, "key {idx}");
    }
    let (_, (rmir, pisa)) = clamp(&l, &rfc);
    println!("poly1305::clamp_r: R-MIR {rmir} steps, PISA-T {pisa} steps");
}

#[test]
fn clamp_r_near_misses_are_refused_by_name() {
    let ir = ir();
    let sym = clamp_r_ir::symbol(ir);
    let nms = clamp_r_ir::near_misses(ir);
    assert_eq!(nms.len(), 7);
    for nm in nms {
        let e = recant_lift::lift(&nm.ir, &sym)
            .expect_err(nm.what)
            .to_string();
        assert!(e.contains(nm.names), "{}: {e}", nm.what);
    }
}

#[test]
fn clamp_r_mutants_are_caught_by_the_runs() {
    let ir = ir();
    let sym = clamp_r_ir::symbol(ir);
    let printed = (MASK as i128).to_string();
    // a dropped clamp bit (bit 0 of byte 4 kept), a limb boundary shifted
    // by a byte (byte 3's top nibble kept, byte 4's cleared), the mask of
    // limb 1 on limb 0
    let mutants = [
        ("a dropped clamp bit", MASK | 1 << 32),
        ("a shifted limb boundary", MASK ^ 0xf0 << 24 ^ 0xff << 32),
        (
            "a wrong limb",
            (MASK & !0xffff_ffff) | (MASK >> 32 & 0xffff_ffff),
        ),
    ];
    for (what, mask) in mutants {
        let bad = clamp_r_ir::edit(ir, &printed, |l| {
            l.replace(&printed, &(mask as i128).to_string())
        });
        let l = recant_lift::lift(&bad, &sym).unwrap_or_else(|e| panic!("{what}: {e}"));
        let caught = keys()
            .iter()
            .any(|r| clamp(&l, r).0 != poly1305::clamp_r(r));
        assert!(caught, "{what}: no key tells the mutant from `clamp_r`");
    }
}
