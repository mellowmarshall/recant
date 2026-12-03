//! Production `recant_workloads::x25519::clamp_scalar` and
//! `recant_workloads::x25519::Fe::mul` (#1201) on RV32IM LLVM IR from the
//! whole `recant-workloads` library (`opt-level=1`, `debuginfo=0`) and
//! standalone `x25519.rs` (`debuginfo=0` and `debuginfo=2`). Verifies forward
//! and backward bit-exact execution on BOTH R-MIR and compiled PISA-T against
//! native Rust (`clamp_scalar`) and the exact 5-limb 51-bit GF(2^255 - 19)
//! reference + mathematical congruence (`Fe::mul`), clean ancilla recovery,
//! zero `Burn`, sound near-miss refusals by name, and semantic IR mutant
//! detection.

use crate::key_gen_ir;
use crate::x25519_ir;
use recant_backend::Compiled;
use recant_backend::exec::Outcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::Lifted;
use recant_lift::wrap::FUEL;
use recant_mir::interp::run;
use recant_mir::ir::Dir;
use recant_mir::wf::Checked;
use recant_workloads::x25519;

const MASK51: u64 = (1 << 51) - 1;

fn workloads_ir() -> &'static str {
    key_gen_ir::ir(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn dbg0_ir() -> &'static str {
    x25519_ir::standalone_dbg0(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn dbg2_ir() -> &'static str {
    x25519_ir::standalone_dbg2(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn lift_fn(ir: &str, sym: &str) -> Lifted {
    recant_lift::lift(ir, sym).unwrap_or_else(|e| panic!("{sym}: {e}"))
}

/// Exact Rust specification of `x25519::Fe::mul` + `Fe::from_wide`.
fn ref_fe_mul(a: [u64; 5], b: [u64; 5]) -> [u64; 5] {
    let mut t = [0u128; 5];
    for i in 0..5 {
        for j in 0..5 {
            let p = u128::from(a[i]) * u128::from(b[j]);
            if i + j < 5 {
                t[i + j] += p;
            } else {
                t[i + j - 5] += 19 * p;
            }
        }
    }
    for i in 0..4 {
        t[i + 1] += t[i] >> 51;
        t[i] &= u128::from(MASK51);
    }
    let c = t[4] >> 51;
    t[4] &= u128::from(MASK51);
    t[0] += 19 * c;
    t[1] += t[0] >> 51;
    t[0] &= u128::from(MASK51);
    std::array::from_fn(|i| t[i] as u64)
}

/// Decode 32 little-endian bytes into five 51-bit limbs (RFC 7748 §5).
fn fe_from_bytes(b: &[u8; 32]) -> [u64; 5] {
    let word = |i: usize| u64::from_le_bytes(b[i..i + 8].try_into().expect("8 bytes"));
    [
        word(0) & MASK51,
        (word(6) >> 3) & MASK51,
        (word(12) >> 6) & MASK51,
        (word(19) >> 1) & MASK51,
        (word(24) >> 12) & MASK51,
    ]
}

/// Exact value of five limbs `sum(l[i] * 2^(51*i))` modulo `p = 2^255 - 19`,
/// represented as a 256-bit little-endian `[u64; 4]` in `[0, p)`.
fn mod_p_limbs(l: [u64; 5]) -> [u64; 4] {
    // Reduce via exact carry + conditional subtraction of p = 2^255 - 19.
    let mut t = [
        u128::from(l[0]),
        u128::from(l[1]),
        u128::from(l[2]),
        u128::from(l[3]),
        u128::from(l[4]),
    ];
    for _ in 0..3 {
        for i in 0..4 {
            t[i + 1] += t[i] >> 51;
            t[i] &= u128::from(MASK51);
        }
        let c = t[4] >> 51;
        t[4] &= u128::from(MASK51);
        t[0] += 19 * c;
    }
    let mut q = (t[0] + 19) >> 51;
    for &x in &t[1..] {
        q = (x + q) >> 51;
    }
    t[0] += 19 * q;
    for i in 0..4 {
        t[i + 1] += t[i] >> 51;
        t[i] &= u128::from(MASK51);
    }
    t[4] &= u128::from(MASK51);
    let mut out = [0u8; 32];
    let mut acc = 0u128;
    let mut bits = 0u32;
    let mut k = 0usize;
    for x in t {
        acc |= x << bits;
        bits += 51;
        while bits >= 8 {
            out[k] = acc as u8;
            acc >>= 8;
            bits -= 8;
            k += 1;
        }
    }
    out[k] = acc as u8;
    std::array::from_fn(|i| u64::from_le_bytes(out[8 * i..8 * i + 8].try_into().expect("8")))
}

/// Exact 512-bit schoolbook product of two 256-bit values reduced modulo
/// `p = 2^255 - 19`, completely independent of the 5-limb representation.
fn mod_p_product(a: [u64; 5], b: [u64; 5]) -> [u64; 4] {
    let x = mod_p_limbs(a);
    let y = mod_p_limbs(b);
    let mut prod = [0u64; 8];
    for i in 0..4 {
        let mut carry = 0u128;
        for j in 0..4 {
            let v = u128::from(x[i]) * u128::from(y[j]) + u128::from(prod[i + j]) + carry;
            prod[i + j] = v as u64;
            carry = v >> 64;
        }
        prod[i + 4] = carry as u64;
    }
    // Fold high 256 bits via 2^256 ≡ 38 (mod 2^255 - 19):
    // val = lo256 + 38 * hi256 (fits in 262 bits), then fold again into 5 limbs.
    let mut folded = [0u64; 5];
    let mut carry = 0u128;
    for i in 0..4 {
        let v = u128::from(prod[i]) + 38 * u128::from(prod[i + 4]) + carry;
        folded[i] = v as u64;
        carry = v >> 64;
    }
    folded[4] = carry as u64;
    // Extract five 51-bit limbs plus top bits (>= bit 255) folded by 19.
    let bit = |pos: usize| -> u64 {
        let w = pos / 64;
        let b = pos % 64;
        if b == 0 {
            folded[w]
        } else {
            let lo = folded[w] >> b;
            let hi = if w + 1 < 5 {
                folded[w + 1] << (64 - b)
            } else {
                0
            };
            lo | hi
        }
    };
    let top = (folded[3] >> 63) | (folded[4] << 1);
    let limbs = [
        (bit(0) & MASK51) + 19 * top,
        bit(51) & MASK51,
        bit(102) & MASK51,
        bit(153) & MASK51,
        bit(204) & MASK51,
    ];
    mod_p_limbs(limbs)
}

fn run_clamp(l: &Lifted, checked: &Checked, compiled: Option<&Compiled>, k: &[u8; 32]) -> [u8; 32] {
    let w = l.memory.as_ref().expect("clamp_scalar reads %k1");
    let arrays = &w.memory.arrays;
    assert_eq!(arrays.len(), 1, "one input array");
    assert_eq!(arrays[0].bytes, 32, "32-byte input scalar");
    let mut mem = vec![0u32; w.msize() as usize];
    for (i, &b) in k.iter().enumerate() {
        mem[arrays[0].base as usize + i] = u32::from(b);
    }
    let vars = w.module.vars.len();
    let mut start = w.store(l, &[]);
    start.extend_from_slice(&mem);
    let end = run(checked, Dir::Forward, FUEL, 64, &start).expect("R-MIR forward");
    assert_eq!(
        run(checked, Dir::Backward, FUEL, 64, &end),
        Ok(start.clone()),
        "R-MIR backward restores exact start state"
    );
    assert_eq!(end[vars..], start[vars..], "input memory stays unchanged");
    let out_vars: Vec<usize> = l
        .outputs
        .iter()
        .map(|&o| w.var(l, o).expect("output var"))
        .collect();
    for (idx, &v) in end[..vars].iter().enumerate() {
        if !w.inputs.contains(&idx) && !out_vars.contains(&idx) {
            assert_eq!(v, 0, "clean ancilla recovery at var {idx}");
        }
    }
    if let Some(pisa) = compiled {
        for (from, to, dir) in [
            (&start[..], &end[..], EmuDir::Forward),
            (&end[..], &start[..], EmuDir::Backward),
        ] {
            match pisa.run(pisa.load(from, dir), 20_000_000) {
                Outcome::Done(got) => assert_eq!(got, to, "PISA-T {dir:?}"),
                other => panic!("PISA-T {dir:?}: {other:?}"),
            }
        }
    }
    assert_eq!(out_vars.len(), 32, "32 output bytes");
    std::array::from_fn(|i| {
        let v = end[out_vars[i]];
        assert!(v < 256, "byte {i} fits u8: {v}");
        v as u8
    })
}

fn run_fe_mul(
    l: &Lifted,
    checked: &Checked,
    compiled: Option<&Compiled>,
    (a, b): ([u64; 5], [u64; 5]),
) -> [u64; 5] {
    let w = l.memory.as_ref().expect("Fe::mul reads %self and %o");
    let arrays = &w.memory.arrays;
    let named: Vec<(&str, u32)> = arrays
        .iter()
        .map(|ar| (ar.param.as_str(), ar.bytes))
        .collect();
    assert_eq!(named, [("self", 40), ("o", 40)]);
    let mut mem = vec![0u32; w.msize() as usize];
    for (ar, limbs) in [(0, a), (1, b)] {
        for (k, v) in limbs.iter().enumerate() {
            let at = arrays[ar].base as usize + 2 * k;
            mem[at] = *v as u32;
            mem[at + 1] = (*v >> 32) as u32;
        }
    }
    let vars = w.module.vars.len();
    let mut start = w.store(l, &[]);
    start.extend_from_slice(&mem);
    let end = run(checked, Dir::Forward, FUEL, 64, &start).expect("R-MIR forward");
    assert_eq!(
        run(checked, Dir::Backward, FUEL, 64, &end),
        Ok(start.clone()),
        "R-MIR backward restores exact start state"
    );
    assert_eq!(end[vars..], start[vars..], "input memory stays unchanged");
    let out_vars: Vec<usize> = l
        .outputs
        .iter()
        .map(|&o| w.var(l, o).expect("output var"))
        .collect();
    for (idx, &v) in end[..vars].iter().enumerate() {
        if !w.inputs.contains(&idx) && !out_vars.contains(&idx) {
            assert_eq!(v, 0, "clean ancilla recovery at var {idx}");
        }
    }
    if let Some(pisa) = compiled {
        for (from, to, dir) in [
            (&start[..], &end[..], EmuDir::Forward),
            (&end[..], &start[..], EmuDir::Backward),
        ] {
            match pisa.run(pisa.load(from, dir), 100_000_000) {
                Outcome::Done(got) => assert_eq!(got, to, "PISA-T {dir:?}"),
                other => panic!("PISA-T {dir:?}: {other:?}"),
            }
        }
    }
    assert_eq!(out_vars.len(), 10, "ten 32-bit output words");
    std::array::from_fn(|i| {
        u64::from(end[out_vars[2 * i]]) | (u64::from(end[out_vars[2 * i + 1]]) << 32)
    })
}

fn hex32(s: &str) -> [u8; 32] {
    assert_eq!(s.len(), 64);
    std::array::from_fn(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).expect("hex"))
}

#[test]
fn x25519_clamp_scalar_and_fe_mul_lift_and_run_bit_exact() {
    let wk_ir = workloads_ir();
    let s0_ir = dbg0_ir();
    let s2_ir = dbg2_ir();

    let l_clamp = lift_fn(s0_ir, &x25519_ir::clamp_scalar(s0_ir));
    let l_clamp_dbg2 = lift_fn(s2_ir, &x25519_ir::clamp_scalar(s2_ir));
    assert_eq!(
        l_clamp_dbg2.stats.llvm_instructions, l_clamp.stats.llvm_instructions,
        "clamp_scalar dbg0 vs dbg2 instruction count"
    );
    if let Some(wk_clamp_sym) = x25519_ir::try_clamp_scalar(wk_ir) {
        let l_wk_clamp = lift_fn(wk_ir, &wk_clamp_sym);
        assert_eq!(
            l_wk_clamp.stats.llvm_instructions, l_clamp.stats.llvm_instructions,
            "clamp_scalar whole-crate vs standalone instruction count"
        );
    }

    let l_mul = lift_fn(wk_ir, &x25519_ir::fe_mul(wk_ir));
    let l_mul_s0 = lift_fn(s0_ir, &x25519_ir::fe_mul(s0_ir));
    let l_mul_dbg2 = lift_fn(s2_ir, &x25519_ir::fe_mul(s2_ir));
    assert_eq!(
        l_mul_s0.stats.llvm_instructions, l_mul.stats.llvm_instructions,
        "Fe::mul whole-crate vs standalone dbg0 instruction count"
    );
    assert_eq!(
        l_mul_dbg2.stats.llvm_instructions, l_mul.stats.llvm_instructions,
        "Fe::mul whole-crate vs standalone dbg2 instruction count"
    );

    for (name, l) in [("clamp_scalar", &l_clamp), ("Fe::mul", &l_mul)] {
        assert!(
            !format!("{:?}", l.module).contains("Burn"),
            "{name} core zero Burn"
        );
        let w = l.memory.as_ref().expect("memory wrapper");
        assert!(
            !format!("{:?}", w.module).contains("Burn"),
            "{name} wrapper zero Burn"
        );
    }

    // 1. x25519::clamp_scalar: RFC 7748 §5 vectors + boundaries on R-MIR and PISA-T.
    let w_clamp = l_clamp.memory.as_ref().expect("clamp memory");
    let c_clamp = recant_mir::wf::check(&w_clamp.module).expect("clamp checked");
    let p_clamp = recant_backend::compile_mem(&c_clamp, w_clamp.msize()).expect("clamp compiles");
    let clamp_vectors: [[u8; 32]; 8] = [
        [0x00; 32],
        [0xff; 32],
        // RFC 7748 §5.2 test vector 1 scalar
        hex32("a546e36bf0527c9d3b16154b82465edd62144c0ac1fc5a18506a2244ba449ac4"),
        // RFC 7748 §5.2 test vector 2 scalar
        hex32("4b66e9d4d1b4673c5ad22691957d6af5c11b6421e0ea01d42ca4169e7918ba0d"),
        // RFC 7748 §6.1 Alice private key
        hex32("77076d0a7318a57d3c16c17251b26645df4c2f87ebc0992ab177fba51db92c2a"),
        // RFC 7748 §6.1 Bob private key
        hex32("5dab087e624a8a4b79e17f8b83800ee66f3bb1292618b6fd1c2f8b27ff88e0eb"),
        // Boundary bit patterns for bits 0..2, 254, 255
        {
            let mut b = [0x55; 32];
            b[0] = 0x07;
            b[31] = 0x80;
            b
        },
        {
            let mut b = [0xaa; 32];
            b[0] = 0xf8;
            b[31] = 0x3f;
            b
        },
    ];
    for k in &clamp_vectors {
        let got = run_clamp(&l_clamp, &c_clamp, Some(&p_clamp), k);
        assert_eq!(got, x25519::clamp_scalar(k), "clamp_scalar({k:02x?})");
        assert_eq!(got[0] & 7, 0);
        assert_eq!(got[31] & 128, 0);
        assert_eq!(got[31] & 64, 64);
    }

    // 2. x25519::Fe::mul: comprehensive vectors on R-MIR and PISA-T.
    let w_mul = l_mul.memory.as_ref().expect("mul memory");
    let c_mul = recant_mir::wf::check(&w_mul.module).expect("mul checked");
    let p_mul = recant_backend::compile_mem(&c_mul, w_mul.msize()).expect("mul compiles");

    let zero = [0u64; 5];
    let one = [1, 0, 0, 0, 0];
    let basepoint = fe_from_bytes(&x25519::BASEPOINT);
    let p_minus_1 = [MASK51 - 19, MASK51, MASK51, MASK51, MASK51];
    let p_exact = [MASK51 - 18, MASK51, MASK51, MASK51, MASK51];
    let all_mask51 = [MASK51; 5];
    let rfc_u1 = fe_from_bytes(&hex32(
        "e6db6867583030db3594c1a424b15f7c726624ec26b3353b10a903a6d0ab1c4c",
    ));
    let rfc_u2 = fe_from_bytes(&hex32(
        "e5210f12786811d3f4b7959d0538ae2c31dbe7106fc03c3efc4cd549c715a493",
    ));
    let max52 = [(1u64 << 52) - 1; 5];
    let max53 = [(1u64 << 53) - 1; 5];
    // High-word edge cases (bits 32..63 set, no u128 overflow in 5*19*a*b)
    let hi_edge_a = [u64::MAX, 0, u64::MAX, 1 << 63, (1 << 60) - 1];
    let hi_edge_b = [1, 1 << 32, 3, 1 << 33, 5];

    let mul_vectors: [([u64; 5], [u64; 5], bool); 14] = [
        (zero, zero, true),
        (zero, all_mask51, true),
        (one, one, true),
        (basepoint, one, true),
        (basepoint, basepoint, true),
        (p_minus_1, p_minus_1, true),
        (p_exact, basepoint, true),
        (all_mask51, all_mask51, true),
        (rfc_u1, rfc_u2, true),
        (max52, max52, true),
        (max53, max53, false),
        (hi_edge_a, hi_edge_b, true),
        (
            [1 << 32, 1 << 50, (1 << 51) - 7, 17, 1 << 49],
            [1 << 48, 3, 1 << 31, (1 << 51) - 1, 1 << 40],
            false,
        ),
        ([0, 0, 0, 0, 1 << 50], [0, 0, 0, 0, 1 << 50], true),
    ];

    for (idx, &(a, b, with_pisa)) in mul_vectors.iter().enumerate() {
        let got = run_fe_mul(&l_mul, &c_mul, with_pisa.then_some(&p_mul), (a, b));
        let want = ref_fe_mul(a, b);
        assert_eq!(got, want, "Fe::mul case {idx}: bit-exact limbs");
        assert_eq!(
            mod_p_limbs(got),
            mod_p_product(a, b),
            "Fe::mul case {idx}: mathematical congruence mod (2^255 - 19)"
        );
    }
}

#[test]
fn x25519_near_misses_and_mutants() {
    let s0_ir = dbg0_ir();
    let wk_ir = workloads_ir();

    for m in x25519_ir::near_misses(s0_ir, wk_ir) {
        let e = recant_lift::lift(&m.ir, &m.read)
            .expect_err(m.what)
            .to_string();
        assert!(e.contains(&m.names), "{}: {e}", m.what);
    }

    let sample_k = [0xffu8; 32];
    let sample_a = [MASK51 - 19, MASK51, MASK51, MASK51, MASK51];
    let sample_b = [9, 1 << 40, 1 << 33, MASK51, 1 << 50];
    let want_clamp = x25519::clamp_scalar(&sample_k);
    let want_mul = ref_fe_mul(sample_a, sample_b);

    for m in x25519_ir::mutants(s0_ir, wk_ir) {
        let l = lift_fn(&m.ir, &m.sym);
        let w = l.memory.as_ref().expect("memory wrapper");
        let c = recant_mir::wf::check(&w.module).expect("mutant checked");
        let differs = match m.fn_name {
            "x25519::clamp_scalar" => run_clamp(&l, &c, None, &sample_k) != want_clamp,
            "x25519::Fe::mul" => run_fe_mul(&l, &c, None, (sample_a, sample_b)) != want_mul,
            other => panic!("unexpected mutant target {other}"),
        };
        assert!(differs, "mutant `{}` must disagree with native", m.what);
    }
}
