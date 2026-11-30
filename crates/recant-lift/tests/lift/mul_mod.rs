//! `poly1305::mul_mod` (#998, slice S1 of #962) on its real program, the
//! RV32IM IR of the whole `recant-workloads` library: its loop of five
//! blocks folded (`recant_lift::trip_fold`'s second shape), its local
//! array `%t` of 64-bit words forwarded, `carry` inlined, the `[40 x i8]`
//! return slot written as two-word `i64` stores. The lifted program runs
//! forward and backward on R-MIR and PISA-T bit-exact against the native
//! function on RFC 8439 §2.5.2's three calls (their accumulators the
//! RFC's), the limb ends, high words and the wrap `2^130 = 5`; the
//! one-line near misses are refused by name, and each IR mutant lifts to
//! a program the inputs catch. The inputs are here, beside the native
//! function (recant-smt's twin proves the program for all of them).

use crate::mul_mod_ir;
use recant_backend::exec::Outcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::Lifted;
use recant_lift::wrap::FUEL;
use recant_mir::interp::run;
use recant_mir::ir::Dir;
use recant_workloads::poly1305;

const MASK26: u64 = (1 << 26) - 1;

/// A number below `2^130` (`v` and bits 128, 129 in `top`) as five 26-bit
/// limbs (`poly1305`'s own split).
fn limbs(v: u128, top: u64) -> [u64; 5] {
    let l = |s: u32| ((v >> s) as u64) & MASK26;
    [l(0), l(26), l(52), l(78), ((v >> 104) as u64) | (top << 24)]
}

/// `h` fully reduced modulo `2^130 - 5` (`poly1305::mac`'s last steps).
fn reduced(mut h: [u64; 5]) -> [u64; 5] {
    for _ in 0..3 {
        poly1305::carry(&mut h);
    }
    let mut g = h;
    g[0] += 5;
    for i in 0..4 {
        g[i + 1] += g[i] >> 26;
        g[i] &= MASK26;
    }
    match g[4] >> 26 {
        0 => h,
        _ => {
            g[4] &= MASK26;
            g
        }
    }
}

fn hex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).expect("hex"))
        .collect()
}

/// RFC 8439 §2.5.2: the key and the message.
const KEY: &str = "85d6be7857556d337f4452fe42d506a80103808afb0db2fd4abff6af4149f51b";
/// RFC 8439 §2.5.2's message.
const MSG: &[u8] = b"Cryptographic Forum Research Group";
/// RFC 8439 §2.5.2's tag.
const TAG: &str = "a8061dc1305136c6c22b8baf0c0127a9";
/// RFC 8439 §2.5.2's accumulator after each block, `((Acc + Block) * r) % P`.
const ACC: [&str; 3] = [
    "2c88c77849d64ae9147ddeb88e69c83fc",
    "2d8adaf23b0337fa7cccfb4ea344b30de",
    "28d31b7caff946c77c8844335369d03a7",
];

/// A number of up to 33 hex digits (below `2^132`) as limbs.
fn limbs_of(hex_digits: &str) -> [u64; 5] {
    let n = hex_digits.len();
    let (top, low) = hex_digits.split_at(n.saturating_sub(32));
    let top = u64::from_str_radix(if top.is_empty() { "0" } else { top }, 16).expect("hex");
    limbs(u128::from_str_radix(low, 16).expect("hex"), top)
}

/// RFC 8439 §2.5.2's three calls of `mul_mod`: `(Acc + Block, r)`, each
/// `Acc` the one before it.
fn rfc_calls() -> Vec<([u64; 5], [u64; 5])> {
    let key = hex(KEY);
    let r = limbs(poly1305::clamp_r(key[..16].try_into().expect("16")), 0);
    let mut h = [0u64; 5];
    let mut out = Vec::new();
    for block in MSG.chunks(16) {
        let mut b = [0u8; 17];
        b[..block.len()].copy_from_slice(block);
        b[block.len()] = 1;
        let n = limbs(
            u128::from_le_bytes(b[..16].try_into().expect("16")),
            u64::from(b[16]),
        );
        let mut a = h;
        for i in 0..5 {
            a[i] += n[i];
        }
        out.push((a, r));
        h = poly1305::mul_mod(&a, &r);
    }
    out
}

/// The inputs: RFC 8439 §2.5.2's calls; zero; the largest 26-bit limbs;
/// `2^130` and `2^208` (`2^130 = 5`: the product's terms that wrap);
/// limbs with high words (each operand's `hi` across the product's cross
/// terms); and 24 others, `h` below `2^34` and `r` below `2^25` (or the
/// other way about), where no native sum overflows.
fn cases() -> Vec<([u64; 5], [u64; 5])> {
    let mut out = rfc_calls();
    let one = [1, 0, 0, 0, 0];
    out.extend([
        ([0; 5], [0; 5]),
        ([MASK26; 5], [MASK26; 5]),
        ([MASK26; 5], one),
        ([0, 0, 0, 0, 1 << 26], one),
        ([0, 0, 0, 0, 1], [0, 0, 0, 0, 1]),
        ([(1 << 34) - 1; 5], [(1 << 25) - 1; 5]),
        ([(1 << 25) - 1; 5], [(1 << 34) - 1; 5]),
        (
            [1 << 32, 1 << 33, 3 << 32, 0, 1],
            [MASK26, 1, 0, 1 << 24, 5],
        ),
    ]);
    let mut x: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut next = |bits: u32| {
        x = x
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (x >> 11) & ((1 << bits) - 1)
    };
    for k in 0..24 {
        let (hb, rb) = if k % 2 == 0 { (34, 25) } else { (25, 34) };
        let h: [u64; 5] = std::array::from_fn(|_| next(hb));
        let r: [u64; 5] = std::array::from_fn(|_| next(rb));
        out.push((h, r));
    }
    out
}

fn ir() -> &'static str {
    mul_mod_ir::ir(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn lifted(ir: &str) -> Lifted {
    recant_lift::lift(ir, &mul_mod_ir::symbol(ir)).unwrap_or_else(|e| panic!("mul_mod: {e}"))
}

/// `l` on `(h, r)`: the result limbs from R-MIR forward (the backward run
/// giving back the start) and, when `pisa`, the same run on PISA-T both
/// ways.
fn run_on(l: &Lifted, (h, r): ([u64; 5], [u64; 5]), pisa: bool) -> [u64; 5] {
    let w = l.memory.as_ref().expect("`mul_mod` reads `%h` and `%r`");
    let arrays = &w.memory.arrays;
    let named: Vec<(&str, u32)> = arrays.iter().map(|a| (a.param.as_str(), a.bytes)).collect();
    assert_eq!(named, [("h", 40), ("r", 40)]);
    let mut mem = vec![0u32; w.msize() as usize];
    for (a, limbs) in [(0, h), (1, r)] {
        for (k, v) in limbs.iter().enumerate() {
            let at = arrays[a].base as usize + 2 * k;
            mem[at] = *v as u32;
            mem[at + 1] = (*v >> 32) as u32;
        }
    }
    let vars = w.module.vars.len();
    let mut start = w.store(l, &[]);
    start.extend_from_slice(&mem);
    let c = recant_mir::wf::check(&w.module).expect("checked");
    let end = run(&c, Dir::Forward, FUEL, 64, &start).expect("runs forward");
    assert_eq!(run(&c, Dir::Backward, FUEL, 64, &end), Ok(start.clone()));
    assert_eq!(end[vars..], start[vars..], "the inputs stay");
    if pisa {
        let p = recant_backend::compile_mem(&c, w.msize()).expect("compiles");
        for (from, to, dir) in [
            (&start[..], &end[..], EmuDir::Forward),
            (&end[..], &start[..], EmuDir::Backward),
        ] {
            match p.run(p.load(from, dir), 50_000_000) {
                Outcome::Done(m) => assert_eq!(m, to, "PISA-T {dir:?}"),
                o => panic!("PISA-T {dir:?}: {o:?}"),
            }
        }
    }
    assert_eq!(l.outputs.len(), 10, "ten result words");
    let word = |k: usize| u64::from(end[w.var(l, l.outputs[k]).expect("a result word")]);
    std::array::from_fn(|i| word(2 * i) | (word(2 * i + 1) << 32))
}

#[test]
fn the_inputs_hold_rfc_8439_section_2_5_2() {
    let calls = rfc_calls();
    assert_eq!(calls.len(), 3, "34 bytes: three blocks");
    for (k, (a, r)) in calls.iter().enumerate() {
        let acc = reduced(poly1305::mul_mod(a, r));
        assert_eq!(acc, limbs_of(ACC[k]), "block {k}");
    }
    let key: Vec<u8> = (0..64)
        .step_by(2)
        .map(|i| u8::from_str_radix(&KEY[i..i + 2], 16).expect("hex"))
        .collect();
    let tag = poly1305::mac(key[..].try_into().expect("32"), MSG);
    let hex: String = tag.iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(hex, TAG);
}

#[test]
fn mul_mod_lifts_and_matches_native_forward_and_backward() {
    let l = lifted(ir());
    for (k, case) in cases().into_iter().enumerate() {
        let want = poly1305::mul_mod(&case.0, &case.1);
        assert_eq!(run_on(&l, case, k < 11), want, "case {k}: {case:?}");
    }
}

#[test]
fn mul_mod_near_misses_are_refused_by_name_by_the_lifter() {
    let ir = ir();
    let sym = mul_mod_ir::symbol(ir);
    for nm in mul_mod_ir::near_misses(ir) {
        let e = recant_lift::lift(&nm.ir, &sym)
            .expect_err(nm.what)
            .to_string();
        assert!(e.contains(nm.names), "{}: {e}", nm.what);
    }
}

#[test]
fn mul_mod_mutants_lift_to_programs_the_inputs_catch() {
    for (what, m) in mul_mod_ir::mutants(ir()) {
        let l = lifted(&m);
        let caught = cases()
            .into_iter()
            .any(|case| run_on(&l, case, false) != poly1305::mul_mod(&case.0, &case.1));
        assert!(caught, "{what}: no input tells it apart");
    }
}
