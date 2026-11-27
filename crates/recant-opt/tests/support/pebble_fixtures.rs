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
