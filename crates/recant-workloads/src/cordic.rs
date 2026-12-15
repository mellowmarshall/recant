//! CORDIC in vectoring mode for the integer EKF ([`ekf_q16`](crate::ekf_q16)): atan2 and
//! hypot of a Q16.16 vector with shifts, adds and one final multiply; and
//! in rotation mode ([`rotate`], [`cos_sin`]) with the same formats, table
//! and gain.
//!
//! # Algorithm
//!
//! For a Q16.16 vector (x, y) ≠ (0, 0):
//!
//! 1. Widen to `i64` with [`GUARD_BITS`] = 16 extra fraction bits (units
//!    2^−32), so |x|, |y| ≤ 2^47.
//! 2. Pre-rotate into the right half plane, exactly: if x < 0 and y ≥ 0,
//!    (x, y) ← (y, −x) and z = +π/2; if x < 0 and y < 0, (x, y) ← (−y, x)
//!    and z = −π/2; else z = 0. The angle left is in [−π/2, π/2].
//! 3. For i = 0, 1, …, [`ITERATIONS`] − 1, rotate toward the x axis:
//!    if y ≥ 0, (x, y) ← (x + (y ≫ i), y − (x ≫ i)) and z += α_i;
//!    else (x, y) ← (x − (y ≫ i), y + (x ≫ i)) and z −= α_i. Here ≫ is
//!    the arithmetic shift (floor) and α_i = [`ATAN_TABLE`]\[i\].
//! 4. angle = [`wrap_angle`]( round_shift(z, 16) ): z in units of 2^−32
//!    rounded half up to Q16.16, then wrapped into [−π, π) (the Q16.16 π
//!    of [`q16`](crate::q16)). magnitude = round_shift(x·[`INV_GAIN`], 56):
//!    x in units of 2^−32 times 1/K in units of 2^−40, rounded half up to
//!    Q16.16.
//!
//! (0, 0) gives angle 0 and magnitude 0, as f64 `atan2` and `hypot` do.
//! Every intermediate fits: the pre-rotation keeps |x|, |y| ≤ 2^47, the
//! iterations grow the length by at most K ≈ 1.647, so |x|, |y| < 2^48.3;
//! |z| < 2^35; x·INV_GAIN < 2^89 in `i128`.
//!
//! # Rotation mode
//!
//! [`rotate`] turns a Q16.16 vector (x, y) by the Q16.16 angle θ:
//!
//! 1. w = [`wrap_angle`](θ), in [−π, π); z = w·2^16 (units 2^−32 rad).
//!    Widen x and y as in step 1 above.
//! 2. Pre-rotate exactly: if z > [`HALF_PI`], (x, y) ← (−y, x) and
//!    z −= HALF_PI; if z < −HALF_PI, (x, y) ← (y, −x) and z += HALF_PI.
//!    Then |z| ≤ HALF_PI, below Σ α_i ≈ 1.743 rad.
//! 3. For i = 0, 1, …, N − 1, rotate toward z = 0: if z ≥ 0,
//!    (x, y) ← (x − (y ≫ i), y + (x ≫ i)) and z −= α_i; else
//!    (x, y) ← (x + (y ≫ i), y − (x ≫ i)) and z += α_i.
//! 4. Each component is round_shift(v·INV_GAIN, 56), Q16.16 in an `i64`.
//!
//! The bounds of the vectoring mode hold: |x|, |y| < 2^48.3 and
//! v·INV_GAIN < 2^89. The vector turns by w·2^−16 rad less the residual
//! z_N, |z_N| ≤ α_{N−1} = 2^−19 rad, and the table and HALF_PI roundings
//! (½ unit each, at most 10.5·2^−32 rad). With |v|_raw the input length in
//! LSB, each component is within, in LSB, of the exact turn by
//! w·2^−16 rad:
//!
//! ```text
//! 0.5 (output rounding) + |v|_raw·(2^−19 + 10.5·2^−32 + 10⁻¹²)
//!     + N·√2·2^−16 (the shift errors)
//! ```
//!
//! i.e. ≈ 0.63 LSB for [`cos_sin`] (|v|_raw = 2^16). The wrap moves θ by a
//! multiple of 2·PI, which is 0.833 LSB short of 2π per turn.
//!
//! # Constants
//!
//! - α_i = round(atan(2^−i)·2^32), half up, units of 2^−32 rad. The
//!   literals were computed to 80 digits; the test recomputes them from
//!   f64 `atan` and checks that each f64 value is at least 0.02 units from
//!   a tie, so the f64 computation decides every rounding.
//! - [`HALF_PI`] = round(π/2·2^32), half up.
//! - [`INV_GAIN`] = round(2^40 / K), half up, with K = Π_{i<N} √(1 + 2^−2i)
//!   the gain of the N = [`ITERATIONS`] micro-rotations.
//!
//! # Iteration count and error bound
//!
//! N = 20. Without rounding, vectoring leaves a residual angle of at most
//! α_{N−1} = atan(2^−19) ≈ 0.125 LSB (Q16.16 radians): each step keeps
//! |θ_{i+1}| ≤ α_i because α_{i−1} ≤ 2·α_i. The floor shifts add an error
//! vector of length < √2 units (2^−32) at each step i ≥ 1, which turns the
//! vector by at most about √2 / (|v|·2^32) rad (|v| the input length in
//! metres; the micro-rotations never shorten the vector and the shift
//! errors shorten it by less than 20·√2 units, which the factor 1.5 below
//! covers for |v| ≥ 1 LSB); there are N − 1 such turns and the last one
//! also enters the residual. Each table entry is within ½ unit. With
//! |v|_raw the input length in LSB, the angle error against the exact
//! atan2 is at most, in LSB:
//!
//! ```text
//! 0.5 (output rounding) + 2^16·atan(2^−19) + (N+1)·2^−17 + 1.5·N / |v|_raw
//!     + 0.834 if the wrap moved the angle (2·PI is 0.833 LSB short of 2π)
//! ```
//!
//! i.e. ≈ 0.63 LSB away from the branch cut for |v| ≥ 1 m. The magnitude
//! error is at most 0.5 LSB (output rounding) + N·√2·2^−16 LSB (the shift
//! errors, divided by K after the gain K) + |v|_raw·3·10⁻¹² (the residual
//! angle's cosine and the rounding of 1/K).

use crate::q16::{FRAC_BITS, ONE, Q16Error, narrow, round_shift, wrap_angle};

/// Number of micro-rotations N.
pub const ITERATIONS: usize = 20;

/// Extra fraction bits of the internal vector (units 2^−32).
pub const GUARD_BITS: u32 = 16;

/// Fraction bits of the internal angle and of [`ATAN_TABLE`] (2^−32 rad).
pub const ANGLE_BITS: u32 = 32;

/// Fraction bits of [`INV_GAIN`].
pub const INV_GAIN_BITS: u32 = 40;

/// round(atan(2^−i)·2^32), half up, for i < [`ITERATIONS`].
pub const ATAN_TABLE: [i64; ITERATIONS] = [
    3_373_259_426,
    1_991_351_318,
    1_052_175_346,
    534_100_635,
    268_086_748,
    134_174_063,
    67_103_403,
    33_553_749,
    16_777_131,
    8_388_597,
    4_194_303,
    2_097_152,
    1_048_576,
    524_288,
    262_144,
    131_072,
    65_536,
    32_768,
    16_384,
    8_192,
];

/// round(π/2·2^32), half up.
pub const HALF_PI: i64 = 6_746_518_852;

/// round(2^40 / K), half up, K = Π_{i<N} √(1 + 2^−2i).
pub const INV_GAIN: i64 = 667_681_663_044;

/// The polar form of a vector.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Polar {
    /// The length, Q16.16 in an `i64` (it can exceed the `i32` range).
    pub magnitude: i64,
    /// The angle in [−π, π), Q16.16 radians.
    pub angle: i32,
}

/// The CORDIC polar form of the Q16.16 vector (x, y) (module docs).
pub fn vector(x: i32, y: i32) -> Polar {
    if x == 0 && y == 0 {
        return Polar {
            magnitude: 0,
            angle: 0,
        };
    }
    let (mut x, mut y) = (i64::from(x) << GUARD_BITS, i64::from(y) << GUARD_BITS);
    let mut z = 0i64;
    if x < 0 {
        (x, y, z) = if y >= 0 {
            (y, -x, HALF_PI)
        } else {
            (-y, x, -HALF_PI)
        };
    }
    for (i, &a) in ATAN_TABLE.iter().enumerate() {
        let (dx, dy) = (y >> i, x >> i);
        if y >= 0 {
            x += dx;
            y -= dy;
            z += a;
        } else {
            x -= dx;
            y += dy;
            z -= a;
        }
    }
    let angle = round_shift(i128::from(z), ANGLE_BITS - FRAC_BITS) as i32;
    let shift = GUARD_BITS + INV_GAIN_BITS;
    Polar {
        magnitude: round_shift(i128::from(x) * i128::from(INV_GAIN), shift) as i64,
        angle: wrap_angle(angle),
    }
}

/// atan2(y, x) in [−π, π), Q16.16 radians (module docs).
pub fn atan2(y: i32, x: i32) -> i32 {
    vector(x, y).angle
}

/// √(x² + y²) in Q16.16, or overflow above the `i32` range.
pub fn hypot(x: i32, y: i32) -> Result<i32, Q16Error> {
    narrow(i128::from(vector(x, y).magnitude))
}

/// The CORDIC rotation of the Q16.16 vector (x, y) by the Q16.16 angle
/// `angle` (module docs, rotation mode): the turned vector, each component
/// Q16.16 in an `i64` (it can exceed the `i32` range).
pub fn rotate(x: i32, y: i32, angle: i32) -> (i64, i64) {
    let (mut x, mut y) = (i64::from(x) << GUARD_BITS, i64::from(y) << GUARD_BITS);
    let mut z = i64::from(wrap_angle(angle)) << (ANGLE_BITS - FRAC_BITS);
    if z > HALF_PI {
        (x, y, z) = (-y, x, z - HALF_PI);
    } else if z < -HALF_PI {
        (x, y, z) = (y, -x, z + HALF_PI);
    }
    for (i, &a) in ATAN_TABLE.iter().enumerate() {
        let (dx, dy) = (y >> i, x >> i);
        if z >= 0 {
            x -= dx;
            y += dy;
            z -= a;
        } else {
            x += dx;
            y -= dy;
            z += a;
        }
    }
    let shift = GUARD_BITS + INV_GAIN_BITS;
    let scale = |v: i64| round_shift(i128::from(v) * i128::from(INV_GAIN), shift) as i64;
    (scale(x), scale(y))
}

/// (cos θ, sin θ) in Q16.16 of the Q16.16 angle θ: [`rotate`] of (1, 0).
pub fn cos_sin(angle: i32) -> (i32, i32) {
    let (c, s) = rotate(ONE, 0, angle);
    (c as i32, s as i32)
}
