//! Real Rust whose RV32IM code the measured CMOS count must refuse
//! (crates/recant-baseline/src/kernel.rs, Refused): built only by
//! `tests/kernel.rs` as a module of the count's harness, never lifted.

/// A dense `match` whose arms compute different things: LLVM writes it
/// as a jump table, an indirect jump (`jr`) inside the function.
#[inline(never)]
pub fn dispatch(op: u32, x: u32) -> u32 {
    match op {
        0 => x.wrapping_mul(3),
        1 => x ^ 0x5555_5555,
        2 => x.rotate_left(5),
        3 => x.wrapping_sub(17),
        4 => x >> 3,
        5 => !x,
        6 => x.wrapping_add(x << 7),
        7 => x.count_ones(),
        8 => x | 0x0f0f,
        9 => x.swap_bytes(),
        _ => 0,
    }
}

/// The work of [`tail`], kept out of line.
#[inline(never)]
pub fn mix(x: u32) -> u32 {
    x.wrapping_mul(0x9e37_79b9) ^ (x >> 15)
}

/// A call in tail position: the code leaves for [`mix`] and does not come
/// back (a tail call: a jump that does not link).
#[inline(never)]
pub fn tail(x: u32) -> u32 {
    mix(x ^ 0xdead_beef)
}

/// A struct whose `Default` representation has a non-zero field: the RTL
/// harness must refuse to measure it against a zero-initialized lifted run.
pub struct NonZeroDefault {
    pub bias: u32,
}

impl Default for NonZeroDefault {
    fn default() -> Self {
        Self { bias: 1 }
    }
}

/// Branches on `s.bias`: on zeroed memory it returns `x`, whereas on
/// `NonZeroDefault::default()` it would take the non-zero branch.
#[inline(never)]
pub fn nonzero_default_ref(s: &NonZeroDefault, x: u32) -> u32 {
    if s.bias != 0 {
        x.wrapping_add(1)
    } else {
        x
    }
}
