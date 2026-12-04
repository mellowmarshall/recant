//! Whole `aes128::decrypt_block` (#1179) on its real RV32IM IR in the whole
//! `recant-workloads` library (`key_gen_ir::ir`, `opt-level=1`, `debuginfo=0`)
//! and standalone `aes128.rs` (`debuginfo=2`). Tier 1 lifts `decrypt_block`
//! and checks its shape, callee procedures (`sbox`, `inv_sbox`), output count,
//! and zero `Burn`. Tier 2 runs forward and backward on R-MIR and compiled
//! PISA-T bit-exact against native `aes128::decrypt_block` across FIPS-197
//! Appendix C.1 & B, full encrypt/decrypt round-trip, and all-zero / all-ones
//! blocks, and checks sound near-misses and semantic IR mutants.

use crate::aes_decrypt_ir as dec;
use crate::key_gen_ir;
use recant_backend::exec::Outcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::Lifted;
use recant_mir::interp::run;
use recant_mir::ir::Dir;
use recant_workloads::aes128;

fn ir() -> &'static str {
    key_gen_ir::ir(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn dbg2_ir() -> &'static str {
    dec::standalone_dbg2(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn lift(ir: &str) -> Lifted {
    recant_lift::lift(ir, &dec::decrypt(ir)).unwrap_or_else(|e| panic!("decrypt_block: {e}"))
}

fn bytes<const N: usize>(hex: &str) -> [u8; N] {
    let v: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).expect("hex"))
        .collect();
    v.try_into().expect("length")
}

/// FIPS-197 Appendix C.1 and Appendix B: key, plaintext, ciphertext.
const C1: [&str; 3] = [
    "000102030405060708090a0b0c0d0e0f",
    "00112233445566778899aabbccddeeff",
    "69c4e0d86a7b0430d8cdb78070b4c55a",
];
const B: [&str; 3] = [
    "2b7e151628aed2a6abf7158809cf4f3c",
    "3243f6a8885a308d313198a2e0370734",
    "3925841d02dc09fbdc118597196a0b32",
];

type Steps = (u64, u64);

struct Prepared<'a> {
    l: &'a Lifted,
    c: recant_mir::wf::Checked<'a>,
    pisa: Option<recant_backend::Compiled>,
}

fn prepare(l: &Lifted, pisa: bool) -> Prepared<'_> {
    let w = l.memory.as_ref().expect("a function of arrays");
    let c = recant_mir::wf::check(&w.module).expect("checked");
    let pisa = pisa.then(|| recant_backend::compile_mem(&c, w.msize()).expect("compiles"));
    Prepared { l, c, pisa }
}

fn run_block(
    prep: &Prepared<'_>,
    (key, input): (&[u8; 16], &[u8; 16]),
    want_param: &str,
    with_pisa: bool,
) -> ([u8; 16], Steps) {
    let l = prep.l;
    let w = l.memory.as_ref().expect("a function of arrays");
    let arrays = &w.memory.arrays;
    let named: Vec<(&str, u32, u32)> = arrays
        .iter()
        .map(|a| (a.param.as_str(), a.bytes, a.width))
        .collect();
    assert_eq!(named, [("key", 16, 32), (want_param, 16, 8)]);
    let mut start = w.store(l, &[]);
    let vars = start.len();
    start.resize(vars + w.msize() as usize, 0);
    for (a, src) in arrays.iter().zip([key, input]) {
        let n = a.width as usize / 8;
        for (k, word) in src.chunks(n).enumerate() {
            let mut le = [0u8; 4];
            le[..n].copy_from_slice(word);
            start[vars + a.base as usize + k] = u32::from_le_bytes(le);
        }
    }
    let fuel = l.fuel();
    let (end, rmir) = recant_meter::measure(|| run(&prep.c, Dir::Forward, fuel, 64, &start));
    let end = end.expect("runs forward");
    assert_eq!(
        run(&prep.c, Dir::Backward, fuel, 64, &end),
        Ok(start.clone())
    );
    assert_eq!(end[vars..], start[vars..], "the key and input block stay");
    let out_end = l.inputs.len() + l.outputs.len();
    assert!(
        end[out_end..vars].iter().all(|&v| v == 0),
        "clean ancilla recovery"
    );
    let mut pisa_steps = 0;
    if with_pisa {
        let p = prep.pisa.as_ref().expect("compiled");
        for (from, to, dir) in [
            (&start[..], &end[..], EmuDir::Forward),
            (&end[..], &start[..], EmuDir::Backward),
        ] {
            let (o, work) = recant_meter::measure(|| p.run(p.load(from, dir), 150_000_000));
            match o {
                Outcome::Done(m) => assert_eq!(m, to, "PISA-T {dir:?}"),
                o => panic!("PISA-T {dir:?}: {o:?}"),
            }
            if dir == EmuDir::Forward {
                pisa_steps = work.get(recant_meter::Unit::Emu);
            }
        }
    }
    assert_eq!(l.outputs.len(), 16, "16 result bytes");
    let mut out = [0u8; 16];
    for (o, &v) in out.iter_mut().zip(&l.outputs) {
        let at = w.var(l, v).expect("a result byte");
        assert!(end[at] <= 0xff, "a byte");
        *o = end[at] as u8;
    }
    (out, (rmir.get(recant_meter::Unit::Interp), pisa_steps))
}

fn calls(l: &Lifted) -> (Vec<String>, usize) {
    let w = l.memory.as_ref().expect("arrays");
    let procs = w
        .program
        .procs
        .iter()
        .map(|p| p.name.text.clone())
        .collect();
    let main = w.module.main.blocks.iter().flat_map(|b| &b.body);
    let n = main
        .filter(|i| matches!(i, recant_mir::ir::Instr::Call { .. }))
        .count();
    (procs, n)
}

#[test]
fn decrypt_block_lifts_whole_on_sbox_and_inv_sbox_procedures() {
    let ir = ir();
    let l = lift(ir);
    assert!(l.stats.llvm_instructions < recant_lift::embed::MAX_UNROLLED);
    let sbox = recant_lift::scall::proc_name(&dec::sym(ir, "sbox"));
    let inv_sbox = recant_lift::scall::proc_name(&dec::sym(ir, "inv_sbox"));
    let (procs, n) = calls(&l);
    assert_eq!(procs, [sbox, inv_sbox, "main".to_string()]);
    assert_eq!(
        n, 800,
        "200 S-box/InvS-box sites (40 key bytes + 160 state bytes), `call; uncall` in `C` and `inv(C)`"
    );
    let w = l.memory.as_ref().expect("arrays");
    let named: Vec<(&str, u32, u32)> = w
        .memory
        .arrays
        .iter()
        .map(|a| (a.param.as_str(), a.bytes, a.width))
        .collect();
    assert_eq!(named, [("key", 16, 32), ("ciphertext", 16, 8)]);
    assert_eq!(l.outputs.len(), 16, "16 result bytes");
    for m in [&l.module, &w.module] {
        assert!(!format!("{m:?}").contains("Burn"), "zero Burn");
    }

    // Standalone debuginfo=2 lifts to the exact same instruction count and shape.
    let ir_dbg = dbg2_ir();
    let l_dbg = lift(ir_dbg);
    assert_eq!(l_dbg.stats.llvm_instructions, l.stats.llvm_instructions);
    assert_eq!(l_dbg.outputs.len(), 16);
}

#[test]
#[ignore = "tier2"]
fn tier2_aes128_decrypt_block_runs_fips_197_roundtrip_and_boundaries_on_both_engines() {
    let _budget = recant_meter_budgets::budget!();
    let ir = ir();
    let l_dec = lift(ir);
    let l_enc = recant_lift::lift(ir, &dec::sym(ir, "encrypt_block")).expect("encrypt_block lifts");
    let p_dec = prepare(&l_dec, true);
    let p_enc = prepare(&l_enc, false);
    for v in [C1, B] {
        let (key, plain, cipher) = (bytes(v[0]), bytes(v[1]), bytes(v[2]));
        let (got, steps) = run_block(&p_dec, (&key, &cipher), "ciphertext", true);
        assert_eq!(got, aes128::decrypt_block(&key, &cipher));
        assert_eq!(got, plain, "FIPS-197 decrypt key {}", v[0]);
        let (ct, _) = run_block(&p_enc, (&key, &plain), "plaintext", false);
        assert_eq!(ct, cipher, "FIPS-197 encrypt key {}", v[0]);
        let (rt, _) = run_block(&p_dec, (&key, &ct), "ciphertext", false);
        assert_eq!(rt, plain, "round-trip decrypt(encrypt(pt)) key {}", v[0]);
        println!(
            "aes128::decrypt_block key {}: {} LLVM instructions, {} R-MIR instructions, R-MIR {} steps, PISA-T {} instructions",
            v[0], l_dec.stats.llvm_instructions, l_dec.stats.rmir_instructions, steps.0, steps.1
        );
    }
    for (key, block) in [([0u8; 16], [0u8; 16]), ([0xff; 16], [0xff; 16])] {
        let want = aes128::decrypt_block(&key, &block);
        assert_eq!(
            run_block(&p_dec, (&key, &block), "ciphertext", true).0,
            want,
            "{key:02x?} {block:02x?}"
        );
    }
}

#[test]
#[ignore = "tier2"]
fn tier2_aes128_decrypt_near_misses_are_refused_by_name() {
    let _budget = recant_meter_budgets::budget!();
    for m in dec::near_misses(ir()) {
        let e = recant_lift::lift(&m.ir, &m.read)
            .expect_err(m.what)
            .to_string();
        assert!(e.contains(&m.names), "{}: {e}", m.what);
    }
}

#[test]
#[ignore = "tier2"]
fn tier2_aes128_decrypt_ir_mutants_lift_to_programs_c1_catches() {
    let _budget = recant_meter_budgets::budget!();
    let ir = ir();
    let (key, plain, cipher) = (bytes(C1[0]), bytes::<16>(C1[1]), bytes(C1[2]));
    for (what, m) in dec::mutants(ir) {
        let lifted = lift(&m);
        let prep = prepare(&lifted, false);
        let got = run_block(&prep, (&key, &cipher), "ciphertext", false).0;
        assert_ne!(got, plain, "{what}");
    }
}
