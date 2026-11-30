//! Shared R-MIR and Recant pebbling fixtures and entry zero-mask contracts
//! (issues #852, #855, Playbook §4).
//!
//! Single source of truth included by both `recant-opt` (`tests/opt`) and
//! `recant-smt` (`tests/certs/pebble.rs`) so optimization tests and QF_BV
//! forward-equivalence certificates always exercise the exact same kernels
//! and entry contracts, parameterized by `crates/recant-workloads/src/crc32.rs::POLY`.

/// One step of the lifted CRC-32 byte update (`kernels::crc32_byte`'s
/// first bit, its copy out and its uncompute, as the lifter prints it),
/// and the byte's signed test of its last bit copied out too, parameterized
/// by the reflected CRC-32 polynomial (`recant_workloads::crc32::POLY`).
pub fn step(poly: u32) -> String {
    format!(
        "vars crc byte out t0 t1 t2 t3 t4 t5 t6
proc main
begin(%0, %1, %2, %3, %4, %5, %6, %7, %8, %9)
  %10 := %3 ^= (%1 & 1)
  %11 := %4 ^= (%0 >> 1)
  %12 := %5 ^= (%0 & 1)
  %13 := %6 ^= (%12 ^ %10)
  %14 := %7 ^= (%11 ^ {poly})
  %15 := %8 ^= (%11 ^ (%13 * (%14 ^ %11)))
  %16 := %9 ^= ((%1 ^ 128) < (0 ^ 128))
  %17 := %2 ^= (%15 ^ %16)
  %18 := %16 ^= ((%1 ^ 128) < (0 ^ 128))
  %19 := %15 ^= (%11 ^ (%13 * (%14 ^ %11)))
  %20 := %14 ^= (%11 ^ {poly})
  %21 := %13 ^= (%12 ^ %10)
  %22 := %12 ^= (%0 & 1)
  %23 := %11 ^= (%0 >> 1)
  %24 := %10 ^= (%1 & 1)
  end(%0, %1, %17, %24, %23, %22, %21, %20, %19, %18)
"
    )
}

/// Entry contract for [`step`]: `crc` unconstrained, `byte < 256`, every
/// other variable 0.
pub const STEP_ZERO: [u32; 10] = [
    0,
    !0xff,
    u32::MAX,
    u32::MAX,
    u32::MAX,
    u32::MAX,
    u32::MAX,
    u32::MAX,
    u32::MAX,
    u32::MAX,
];

/// Two CRC-32 bit steps into `out` (through `u`, uncomputed), each select
/// `(0 - t) & poly` through the clean `t`, as one region that starts after
/// `a += 5`; `a += 1` ends it. After it, one more bit step into `out`
/// through `t`: `t` is 0 again there, but no longer its head value, so the
/// contract says nothing of it. `poly` is the base CRC-32 polynomial
/// (`recant_workloads::crc32::POLY`) and `p2` is the second step's polynomial.
pub fn two(poly: u32, p2: u32) -> String {
    format!(
        "vars crc out t u a
proc main
begin(%0, %1, %2, %3, %4)
  %5 := %4 += 5
  %6 := %2 ^= (%0 & 1)
  %7 := %3 ^= ((%0 >> 1) ^ ((0 - %6) & {poly}))
  %8 := %6 ^= (%0 & 1)
  %9 := %8 ^= (%7 & 1)
  %10 := %1 ^= ((%7 >> 1) ^ ((0 - %9) & {p2}))
  %11 := %9 ^= (%7 & 1)
  %12 := %11 ^= (%0 & 1)
  %13 := %7 ^= ((%0 >> 1) ^ ((0 - %12) & {poly}))
  %14 := %12 ^= (%0 & 1)
  %15 := %5 += 1
  %16 := %14 ^= (%0 & 1)
  %17 := %10 ^= ((%0 >> 1) ^ ((0 - %16) & {poly}))
  %18 := %16 ^= (%0 & 1)
  end(%0, %17, %18, %13, %15)
"
    )
}

/// Entry contract for [`two`]: `crc` and `a` unconstrained, `out`, `t`, `u` 0.
pub const TWO_ZERO: [u32; 5] = [0, u32::MAX, u32::MAX, u32::MAX, 0];

/// `spec/lang/examples/dot_product.rc` source.
pub const DOT_PRODUCT: &str = include_str!("../../../../spec/lang/examples/dot_product.rc");

/// Entry contract for [`DOT_PRODUCT`]: clean ancilla `x6` (slot 6) is 0.
pub const DOT_PRODUCT_ZERO: [u32; 8] = [0, 0, 0, 0, 0, 0, u32::MAX, 0];

/// `spec/lang/examples/scoped/nested_locals.rc` source.
pub const NESTED_LOCALS: &str =
    include_str!("../../../../spec/lang/examples/scoped/nested_locals.rc");

/// Entry contract for [`NESTED_LOCALS`]: clean ancilla `acc` (slot 2) is 0;
/// `t` (4) and `u` (5) are zero-bracketed inside `sq`.
pub const NESTED_LOCALS_ZERO: [u32; 6] = [0, 0, u32::MAX, 0, 0, 0];

/// `spec/lang/examples/scoped/arx_hash.rc` source.
pub const ARX_HASH: &str = include_str!("../../../../spec/lang/examples/scoped/arx_hash.rc");

/// Loop-free multi-call kernel exercising simultaneous `burn` on `call`/`uncall`
/// pairs, peak `park`/`wake` on live idle inputs (`x`, `tag`), and NullZero
/// `parkz`/`wakez` on clean contract ancillas (`scratch`, `out`) across calls.
pub const MULTI_CALL_PARK: &str = "\
x tag acc scratch out
procedure heavy_a
  acc += x * x;
  acc += x * 3;
  acc += x ^ 85;
  acc += x + 7;
  acc += x + 11;
  acc += x + 13
procedure heavy_b
  scratch += acc + 1;
  scratch += acc * 2;
  scratch += acc + 3;
  scratch += acc + 5;
  scratch += acc + 7
procedure main
  call heavy_a;
  call heavy_b;
  out ^= scratch + tag;
  uncall heavy_b;
  uncall heavy_a
";

/// Entry contract for [`MULTI_CALL_PARK`]: `x` and `tag` unconstrained live;
/// `acc`, `scratch`, and `out` clean 0.
pub const MULTI_CALL_PARK_ZERO: [u32; 5] = [0, 0, u32::MAX, u32::MAX, u32::MAX];

/// Parse and lower a Recant source program to R-MIR.
pub fn lowered(src: &str) -> recant_mir::ir::Module {
    recant_mir::lower::lower(&recant_syntax::parse(src).expect("parses")).expect("lowers")
}

/// The stdlib v0 kernels (`spec/lang/examples/scoped`) Pass 2 is priced on
/// under the CALIBRATED `stage2-10MHz` set (#1000).
pub const STDLIB: [(&str, &str); 11] = [
    (
        "crc32_byte",
        include_str!("../../../../spec/lang/examples/scoped/crc32_byte.rc"),
    ),
    (
        "pid_struct",
        include_str!("../../../../spec/lang/examples/scoped/pid_struct.rc"),
    ),
    (
        "siphash_round",
        include_str!("../../../../spec/lang/examples/scoped/siphash_round.rc"),
    ),
    (
        "fft_bfly_q15",
        include_str!("../../../../spec/lang/examples/scoped/fft_bfly_q15.rc"),
    ),
    (
        "iir_biquad_q14",
        include_str!("../../../../spec/lang/examples/scoped/iir_biquad_q14.rc"),
    ),
    (
        "chacha20_block",
        include_str!("../../../../spec/lang/examples/scoped/chacha20_block.rc"),
    ),
    (
        "q16_sat",
        include_str!("../../../../spec/lang/examples/scoped/q16_sat.rc"),
    ),
    (
        "bitonic8",
        include_str!("../../../../spec/lang/examples/scoped/bitonic8.rc"),
    ),
    (
        "ekf_1d_q16",
        include_str!("../../../../spec/lang/examples/scoped/ekf_1d_q16.rc"),
    ),
    (
        "fir",
        include_str!("../../../../spec/lang/examples/scoped/fir.rc"),
    ),
    (
        "fir_array",
        include_str!("../../../../spec/lang/examples/scoped/fir_array.rc"),
    ),
];

/// One kernel, lowered, with its entry contract and the `// run:` lines
/// whose starts meet it.
pub struct Kernel {
    /// The file's name.
    pub name: &'static str,
    /// The lowered module.
    pub module: recant_mir::ir::Module,
    /// The entry contract.
    pub zero: Vec<u32>,
    /// The stated runs from starts that meet the contract.
    pub runs: Vec<recant_syntax::runs::Run>,
}

/// `src` as a [`Kernel`] under `zero`, or, when `zero` is `None`, under
/// the contract of its run lines: each variable 0 in every start is a
/// clean ancilla.
pub fn kernel(name: &'static str, src: &str, zero: Option<&[u32]>) -> Kernel {
    let module = lowered(src);
    let runs = recant_syntax::runs::runs(src).unwrap_or_else(|e| panic!("{name}: {e}"));
    let zero: Vec<u32> = match zero {
        Some(z) => z.to_vec(),
        None => (0..module.vars.len())
            .map(|i| match runs.iter().all(|r| r.start[i] == 0) {
                true => u32::MAX,
                false => 0,
            })
            .collect(),
    };
    let meets = |r: &recant_syntax::runs::Run| zero.iter().zip(&r.start).all(|(z, w)| z & w == 0);
    let runs: Vec<_> = runs.into_iter().filter(meets).collect();
    assert!(!runs.is_empty(), "{name}: no run line meets the contract");
    Kernel {
        name,
        module,
        zero,
        runs,
    }
}

/// Every kernel of [`STDLIB`], under its run lines' contract.
pub fn stdlib() -> Vec<Kernel> {
    STDLIB
        .iter()
        .map(|&(n, src)| kernel(n, src, None))
        .collect()
}

/// The examples whose `call`/`uncall` pairs in `main` Pass 2 prices, under
/// the contracts of their pebbling certificates.
pub fn call_pairs() -> Vec<Kernel> {
    vec![
        kernel("dot_product", DOT_PRODUCT, Some(&DOT_PRODUCT_ZERO)),
        kernel("nested_locals", NESTED_LOCALS, Some(&NESTED_LOCALS_ZERO)),
        kernel("arx_hash", ARX_HASH, Some(&[u32::MAX; 4])),
    ]
}
