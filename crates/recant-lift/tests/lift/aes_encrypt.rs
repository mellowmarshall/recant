//! Whole `aes128::encrypt_block` (#1025 S3) on its real RV32IM IR in the
//! whole `recant-workloads` library: the inliner takes `round`'s `i1`
//! argument (`false`, then the flag the loop computes) and `expand_key`;
//! the walk of fixed arrays (`recant_lift::fixed`) resolves the round
//! keys' pointer iterator (two pointers into `%keys` compared), the flag
//! `select`ed `undef` once the loop ends, and the copy of `%plaintext`'s
//! bytes not read yet into the state; every S-box is a call of the one
//! `sbox` procedure. The lifted program runs forward and backward on
//! R-MIR and PISA-T bit-exact against native `encrypt_block` and
//! FIPS-197 Appendix C.1 (Baseline A's input) and B, and on the all-zero
//! and all-ones blocks; the near misses are refused by name; the IR
//! mutants lift to programs C.1 catches. Tier 1 lifts it and checks its
//! shape alone (a debug R-MIR run of one block is ~23 s); the runs, near
//! misses and mutants are Tier 2.

use crate::aes_encrypt_ir as enc;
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

fn lift(ir: &str) -> Lifted {
    recant_lift::lift(ir, &enc::encrypt(ir)).unwrap_or_else(|e| panic!("encrypt_block: {e}"))
}

fn bytes<const N: usize>(hex: &str) -> [u8; N] {
    let v: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).expect("hex"))
        .collect();
    v.try_into().expect("length")
}

/// FIPS-197 Appendix C.1 (Baseline A's `aes128` input) and Appendix B:
/// key, plaintext, ciphertext.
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

/// The forward R-MIR steps and PISA-T instructions of one call.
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

/// The lifted `encrypt_block` on `key` and `plaintext` forward and back
/// on R-MIR and, when compiled, on PISA-T (each backward run giving the
/// start back, the inputs kept): the ciphertext and the steps.
fn encrypt(prep: &Prepared<'_>, (key, plain): (&[u8; 16], &[u8; 16])) -> ([u8; 16], Steps) {
    let l = prep.l;
    let w = l.memory.as_ref().expect("a function of arrays");
    let arrays = &w.memory.arrays;
    let named: Vec<(&str, u32, u32)> = arrays
        .iter()
        .map(|a| (a.param.as_str(), a.bytes, a.width))
        .collect();
    assert_eq!(named, [("key", 16, 32), ("plaintext", 16, 8)]);
    let mut start = w.store(l, &[]);
    let vars = start.len();
    start.resize(vars + w.msize() as usize, 0);
    for (a, src) in arrays.iter().zip([key, plain]) {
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
    assert_eq!(end[vars..], start[vars..], "the key and plaintext stay");
    let mut pisa_steps = 0;
    if let Some(p) = &prep.pisa {
        for (from, to, dir) in [
            (&start[..], &end[..], EmuDir::Forward),
            (&end[..], &start[..], EmuDir::Backward),
        ] {
            let (o, work) = recant_meter::measure(|| p.run(p.load(from, dir), 100_000_000));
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

/// The procedures of `l` and the calls in its `main`.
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
fn encrypt_block_lifts_whole_on_one_sbox_procedure() {
    let ir = ir();
    let l = lift(ir);
    assert!(l.stats.llvm_instructions < recant_lift::embed::MAX_UNROLLED);
    let sbox = recant_lift::scall::proc_name(&crate::aes_round_expand_ir::sym(ir, "sbox"));
    let (procs, n) = calls(&l);
    assert_eq!(procs, [sbox, "main".to_string()]);
    assert_eq!(
        n, 800,
        "200 S-box sites (40 key bytes, 160 state bytes), `call; uncall` in `C` and `inv(C)`"
    );
    let w = l.memory.as_ref().expect("arrays");
    let named: Vec<(&str, u32, u32)> = w
        .memory
        .arrays
        .iter()
        .map(|a| (a.param.as_str(), a.bytes, a.width))
        .collect();
    assert_eq!(named, [("key", 16, 32), ("plaintext", 16, 8)]);
    assert_eq!(l.outputs.len(), 16, "16 result bytes");
}

#[test]
#[ignore = "tier2"]
fn tier2_aes128_encrypt_block_runs_fips_197_and_boundaries_on_both_engines() {
    let _budget = recant_meter_budgets::budget!();
    let l = lift(ir());
    let prep = prepare(&l, true);
    for v in [C1, B] {
        let (key, plain) = (bytes(v[0]), bytes(v[1]));
        let (got, steps) = encrypt(&prep, (&key, &plain));
        assert_eq!(got, aes128::encrypt_block(&key, &plain));
        assert_eq!(got, bytes::<16>(v[2]), "FIPS-197 key {}", v[0]);
        println!(
            "aes128::encrypt_block key {}: {} LLVM instructions, {} R-MIR instructions, R-MIR {} steps, PISA-T {} instructions",
            v[0], l.stats.llvm_instructions, l.stats.rmir_instructions, steps.0, steps.1
        );
    }
    for (key, plain) in [([0u8; 16], [0u8; 16]), ([0xff; 16], [0xff; 16])] {
        let want = aes128::encrypt_block(&key, &plain);
        assert_eq!(
            encrypt(&prep, (&key, &plain)).0,
            want,
            "{key:02x?} {plain:02x?}"
        );
    }
}

#[test]
#[ignore = "tier2"]
fn tier2_aes128_encrypt_near_misses_are_refused_by_name() {
    let _budget = recant_meter_budgets::budget!();
    for m in enc::near_misses(ir()) {
        let e = recant_lift::lift(&m.ir, &m.read)
            .expect_err(m.what)
            .to_string();
        assert!(e.contains(&m.names), "{}: {e}", m.what);
    }
}

#[test]
#[ignore = "tier2"]
fn tier2_aes128_encrypt_ir_mutants_lift_to_programs_c1_catches() {
    let _budget = recant_meter_budgets::budget!();
    let ir = ir();
    let (key, plain) = (bytes(C1[0]), bytes(C1[1]));
    for (what, m) in enc::mutants(ir) {
        let lifted = lift(&m);
        let prep = prepare(&lifted, false);
        let got = encrypt(&prep, (&key, &plain)).0;
        assert_ne!(got, bytes::<16>(C1[2]), "{what}");
    }
}
