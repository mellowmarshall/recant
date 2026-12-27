//! `aes128::round` and `aes128::expand_key` (#1031, S2 of #1025) on their
//! real RV32IM IR in the whole `recant-workloads` library: the walk of
//! fixed arrays (`recant_lift::fixed`) rewrites `expand_key`'s pointer
//! iterators, `null` niche, `memset` and copy into its return slot, and
//! `round`'s stores in a block that branches on `last`, into the forms the
//! reader takes; each calls `sbox` as a procedure while it touches arrays.
//! The lifted programs run forward and backward on R-MIR and PISA-T
//! bit-exact against the native functions: in Tier 1 on FIPS-197 Appendix
//! B's first round; in Tier 2 on every round of Appendix B's and C.1's
//! ciphers (`last` false and true), on Appendix A.1's and C.1's keys and
//! on boundary inputs. The near misses are refused by name; the IR mutants
//! lift to programs the vectors catch.

use crate::aes_round_expand_ir as aes;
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

fn lift(ir: &str, func: &str) -> Lifted {
    let s = aes::sym(ir, func);
    recant_lift::lift(ir, &s).unwrap_or_else(|e| panic!("aes128::{func}: {e}"))
}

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

/// `prep` run from `start` forward and backward on R-MIR, and on PISA-T when
/// compiled, through its data memory (each backward run giving the start
/// back): the end, the forward R-MIR steps and PISA-T instructions.
fn engines(prep: &Prepared<'_>, start: &[u32]) -> (Vec<u32>, (u64, u64)) {
    let fuel = prep.l.fuel();
    let (end, rmir) = recant_meter::measure(|| run(&prep.c, Dir::Forward, fuel, 64, start));
    let end = end.expect("runs forward");
    assert_eq!(
        run(&prep.c, Dir::Backward, fuel, 64, &end),
        Ok(start.to_vec())
    );
    let rmir = rmir.get(recant_meter::Unit::Interp);
    let Some(p) = &prep.pisa else {
        return (end, (rmir, 0));
    };
    let mut pisa = 0;
    for (from, to, dir) in [
        (start, &end[..], EmuDir::Forward),
        (&end[..], start, EmuDir::Backward),
    ] {
        let (o, work) = recant_meter::measure(|| p.run(p.load(from, dir), 50_000_000));
        match o {
            Outcome::Done(m) => assert_eq!(m, to, "PISA-T {dir:?}"),
            o => panic!("PISA-T {dir:?}: {o:?}"),
        }
        if dir == EmuDir::Forward {
            pisa = work.get(recant_meter::Unit::Emu);
        }
    }
    (end, (rmir, pisa))
}

/// The lifted `round` on `state`, `key` and `last`: the state after it
/// (the words of `%state` in the data memory), the key's words kept.
fn round(
    prep: &Prepared<'_>,
    (state, key, last): (&[u8; 16], &[u8; 16], bool),
) -> ([u8; 16], (u64, u64)) {
    let w = prep.l.memory.as_ref().expect("arrays");
    let arrays = &w.memory.arrays;
    let named: Vec<(&str, u32, u32)> = arrays
        .iter()
        .map(|a| (a.param.as_str(), a.bytes, a.width))
        .collect();
    assert_eq!(named, [("state", 16, 8), ("round_key", 16, 8)]);
    let mut start = w.store(prep.l, &[u32::from(last)]);
    let vars = start.len();
    start.resize(vars + w.msize() as usize, 0);
    for (a, bytes) in [(0, state), (1, key)] {
        for (k, b) in bytes.iter().enumerate() {
            start[vars + arrays[a].base as usize + k] = u32::from(*b);
        }
    }
    let (end, steps) = engines(prep, &start);
    let at = |a: usize, k: usize| end[vars + arrays[a].base as usize + k];
    let mut out = [0u8; 16];
    for (k, o) in out.iter_mut().enumerate() {
        assert!(at(0, k) <= 0xff, "a byte");
        *o = at(0, k) as u8;
        assert_eq!(at(1, k), u32::from(key[k]), "the round key stays");
    }
    (out, steps)
}

/// The lifted `expand_key` on `key`: its 176 bytes (44 result words).
fn expand(prep: &Prepared<'_>, key: &[u8; 16]) -> ([u8; 176], (u64, u64)) {
    let w = prep.l.memory.as_ref().expect("arrays");
    let arrays = &w.memory.arrays;
    let named: Vec<(&str, u32, u32)> = arrays
        .iter()
        .map(|a| (a.param.as_str(), a.bytes, a.width))
        .collect();
    assert_eq!(named, [("key", 16, 32)]);
    let mut start = w.store(prep.l, &[]);
    let vars = start.len();
    start.resize(vars + w.msize() as usize, 0);
    for (k, word) in key.chunks(4).enumerate() {
        start[vars + arrays[0].base as usize + k] = u32::from_le_bytes(word.try_into().expect("4"));
    }
    let (end, steps) = engines(prep, &start);
    assert_eq!(end[vars..], start[vars..], "the key stays");
    assert_eq!(prep.l.outputs.len(), 44, "44 result words");
    let mut out = [0u8; 176];
    for (k, &o) in prep.l.outputs.iter().enumerate() {
        let v = w.var(prep.l, o).expect("a result word");
        out[4 * k..4 * k + 4].copy_from_slice(&end[v].to_le_bytes());
    }
    (out, steps)
}

fn bytes<const N: usize>(hex: &str) -> [u8; N] {
    let v: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).expect("hex"))
        .collect();
    v.try_into().expect("length")
}

/// FIPS-197 Appendix A.1's and C.1's keys.
const KEY_A1: &str = "2b7e151628aed2a6abf7158809cf4f3c";
#[cfg(feature = "opt-in")]
const KEY_C1: &str = "000102030405060708090a0b0c0d0e0f";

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

/// FIPS-197 Appendix B's and C.1's plaintexts and the state at round 1's start.
#[cfg(feature = "opt-in")]
const PLAIN_B: &str = "3243f6a8885a308d313198a2e0370734";
#[cfg(feature = "opt-in")]
const PLAIN_C1: &str = "00112233445566778899aabbccddeeff";
const ROUND1_B: &str = "193de3bea0f4e22b9ac68d2ae9f84808";

#[test]
fn round_runs_fips_197_appendix_b_round_1_on_both_engines() {
    let ir = ir();
    let l = lift(ir, "round");
    let sbox = recant_lift::scall::proc_name(&aes::sym(ir, "sbox"));
    let (procs, n) = calls(&l);
    assert_eq!(procs, [sbox, "main".to_string()]);
    assert_eq!(
        n, 64,
        "16 sites, each `call; uncall` in `C` and in `inv(C)`"
    );
    let keys = aes128::expand_key(&bytes(KEY_A1));
    let prep = prepare(&l, true);
    let got = round(&prep, (&bytes(ROUND1_B), &keys[1], false)).0;
    assert_eq!(
        got,
        bytes::<16>("a49c7ff2689f352b6b5bea43026a5049"),
        "round 2's start"
    );
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic lifter workload sweep"]
fn aes128_round_runs_fips_197_appendix_b_and_c1_on_both_engines() {
    let ir = ir();
    let l = lift(ir, "round");
    assert!(l.stats.llvm_instructions < recant_lift::embed::MAX_UNROLLED);
    let prep = prepare(&l, true);
    let mut steps = Vec::new();
    // FIPS-197 Appendix B (key A.1) and C.1, round by round
    for (key, plain) in [(KEY_A1, PLAIN_B), (KEY_C1, PLAIN_C1)] {
        let keys = aes128::expand_key(&bytes(key));
        let mut s: [u8; 16] = bytes(plain);
        for (a, k) in s.iter_mut().zip(&keys[0]) {
            *a ^= k;
        }
        if key == KEY_A1 {
            assert_eq!(s, bytes::<16>(ROUND1_B), "round 1's start");
        }
        for (r, k) in keys.iter().enumerate().skip(1) {
            let mut want = s;
            aes128::round(&mut want, k, r == 10);
            let (got, st) = round(&prep, (&s, k, r == 10));
            assert_eq!(got, want, "round {r} of key {key}");
            steps.push(st);
            s = got;
            if key == KEY_A1 && r == 1 {
                assert_eq!(
                    s,
                    bytes::<16>("a49c7ff2689f352b6b5bea43026a5049"),
                    "round 2's start"
                );
            }
        }
        let out = if key == KEY_A1 {
            "3925841d02dc09fbdc118597196a0b32"
        } else {
            "69c4e0d86a7b0430d8cdb78070b4c55a"
        };
        assert_eq!(s, bytes::<16>(out), "the cipher text of key {key}");
    }
    for (state, key) in [
        ([0u8; 16], [0u8; 16]),
        ([0xff; 16], [0xff; 16]),
        (bytes("00ff55aa0f0f3c3c8001fe7f12345678"), bytes(KEY_A1)),
    ] {
        for last in [false, true] {
            let mut want = state;
            aes128::round(&mut want, &key, last);
            assert_eq!(
                round(&prep, (&state, &key, last)).0,
                want,
                "{state:02x?} last {last}"
            );
        }
    }
    let (lo, hi) = (
        steps.iter().min().expect("runs"),
        steps.iter().max().expect("runs"),
    );
    println!(
        "aes128::round: {} LLVM instructions, {} R-MIR instructions (main {}), R-MIR {}..{} steps, PISA-T {}..{} instructions",
        l.stats.llvm_instructions,
        l.memory.as_ref().map_or(0, |w| w
            .module
            .main
            .blocks
            .iter()
            .map(|b| b.body.len())
            .sum::<usize>()),
        l.stats.rmir_instructions,
        lo.0,
        hi.0,
        lo.1,
        hi.1
    );
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic lifter workload sweep"]
fn aes128_expand_key_runs_fips_197_appendix_a1_and_c1_on_both_engines() {
    let ir = ir();
    let l = lift(ir, "expand_key");
    let (_, n) = calls(&l);
    assert_eq!(
        n, 160,
        "40 sites (4 each fourth word), `call; uncall` in `C` and `inv(C)`"
    );
    assert!(l.stats.llvm_instructions < recant_lift::embed::MAX_UNROLLED);
    let prep = prepare(&l, true);
    let (a1, steps) = expand(&prep, &bytes(KEY_A1));
    // FIPS-197 Appendix A.1: w[4] and w[40..44]; Appendix C.1: w[40..44]
    assert_eq!(a1[16..20], bytes::<4>("a0fafe17"));
    assert_eq!(a1[160..], bytes::<16>("d014f9a8c9ee2589e13f0cc8b6630ca6"));
    let c1 = expand(&prep, &bytes(KEY_C1)).0;
    assert_eq!(c1[160..], bytes::<16>("13111d7fe3944a17f307a78b4d2b30c5"));
    for key in [bytes(KEY_A1), bytes(KEY_C1), [0u8; 16], [0xff; 16]] {
        let want: Vec<u8> = aes128::expand_key(&key).concat();
        assert_eq!(expand(&prep, &key).0[..], want[..], "{key:02x?}");
    }
    println!(
        "aes128::expand_key: {} LLVM instructions, {} R-MIR instructions (main {}), R-MIR {} steps, PISA-T {} instructions",
        l.stats.llvm_instructions,
        l.memory.as_ref().map_or(0, |w| w
            .module
            .main
            .blocks
            .iter()
            .map(|b| b.body.len())
            .sum::<usize>()),
        l.stats.rmir_instructions,
        steps.0,
        steps.1
    );
}

#[test]
fn walk_near_misses_are_refused_by_name() {
    for m in aes::near_misses(ir()) {
        let e = recant_lift::lift(&m.ir, &m.read)
            .expect_err(m.what)
            .to_string();
        assert!(e.contains(&m.names), "{}: {e}", m.what);
    }
}

#[test]
fn ir_mutants_lift_to_programs_the_vectors_catch() {
    let ir = ir();
    let key: [u8; 16] = bytes(KEY_A1);
    let keys = aes128::expand_key(&key);
    for (what, func, m) in aes::mutants(ir) {
        let l = lift(&m, func);
        let prep = prepare(&l, false);
        let caught = match func {
            "expand_key" => expand(&prep, &key).0[..] != keys.concat()[..],
            _ => {
                let s: [u8; 16] = bytes(ROUND1_B);
                let mut want = s;
                aes128::round(&mut want, &keys[1], false);
                round(&prep, (&s, &keys[1], false)).0 != want
            }
        };
        assert!(caught, "{what}");
    }
}
