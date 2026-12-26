#![doc = "Edition 2027 native fixed-point scalar types (`q16`, `q32`), `qmul`, conversions, consts, and Law L8 tests."]

use crate::check_harness::{check_ok, reject_code};
use recant_ast::diag::Code;

#[test]
fn fixed_q16_q32_consts_qmul_rounding_and_conversions() {
    let src = r#"edition "2027"
const ONE16: q16 = q16::ONE
const ONE32: q32 = q32::ONE
const HALF16: q16 = q16::from_raw(32768)
const NEG_HALF16: q16 = q16::from_raw(-32768)
const HALF32: q32 = q32::from_raw(2147483648)
const NEG_HALF32: q32 = q32::from_raw(-2147483648)

const assert q16::FRAC_BITS == 16
const assert q32::FRAC_BITS == 32
const assert q16::to_raw(ONE16) == 65536
const assert q32::to_raw(ONE32) == 4294967296
const assert q16::to_raw(q16::from_int(-5)) == -327680
const assert q32::to_raw(q32::from_int(7)) == 30064771072
const assert q16::to_raw(qmul(q16::from_raw(1), HALF16)) == 1
const assert q16::to_raw(qmul(q16::from_raw(-1), HALF16)) == 0
const assert q16::to_raw(qmul(q16::from_raw(-3), HALF16)) == -1
const assert q16::to_raw(qmul(q16::from_int(3), NEG_HALF16)) == -98304
const assert q32::to_raw(qmul(q32::from_raw(1), HALF32)) == 1
const assert q32::to_raw(qmul(q32::from_raw(-1), HALF32)) == 0
const assert q32::to_raw(qmul(q32::from_raw(-3), HALF32)) == -1
const assert q32::to_raw(qmul(q32::from_int(3), NEG_HALF32)) == -6442450944
const assert q32::to_raw(HALF16 as q32) == 2147483648
const assert q16::to_raw(q32::from_raw(32768) as q16) == 1
const assert q16::to_raw(q32::from_raw(-32768) as q16) == 0

const fn lift_step16(x: q16, g: q16) -> q16 {
  return qmul(x, g)
}

const fn lift_step32(x: q32, g: q32) -> q32 {
  return qmul(x, g)
}

const assert q16::to_raw(lift_step16(q16::from_int(2), HALF16)) == 65536
const assert q32::to_raw(lift_step32(q32::from_int(2), HALF32)) == 4294967296

a16: q16
b16: q16
g16: q16
a32: q32
b32: q32
g32: q32
raw32: i32
raw64: i64

fn main() {
  a16 += b16
  a16 -= b16
  a16 ^= b16
  a16 += qmul(b16, g16)
  a16 -= qmul(b16, HALF16)
  a16 ^= qmul(b16, 0)
  a16 += 0
  raw32 += q16::to_raw(a16)
  a16 += q16::from_raw(raw32)
  a16 += q16::from_int(raw32)
  raw32 += a16 as i32
  a16 += raw32 as q16

  a32 += b32
  a32 -= b32
  a32 ^= b32
  a32 += qmul(b32, g32)
  a32 -= qmul(b32, HALF32)
  a32 += 0
  raw64 += q32::to_raw(a32)
  a32 += q32::from_raw(raw64)
  a32 += q32::from_int(raw32)
  raw64 += a32 as i64
  a32 += raw64 as q32
  a32 += a16 as q32
  a16 += a32 as q16
}
"#;
    check_ok(src);
}

#[test]
fn fixed_generics_traits_and_secret_law_l8() {
    let valid = r#"edition "2027"
trait FixedGain {
  fn apply(&mut self, gain: &Self);
}

s16_a: secret q16
s16_b: secret q16
s32_a: secret q32
s32_b: secret q32
p16: q16
p16_b: q16

impl FixedGain for q16 {
  fn apply(&mut self, gain: &Self) {
    local tmp: q16 = qmul(self, gain) {
      skip
    } delocal tmp = qmul(self, gain)
  }
}

fn add_any<T>(dst: &mut T, src: &T) {
  dst += src
}

fn main() {
  cant add_any(&mut p16, &p16_b)
  cant p16.apply(&p16_b)
  s16_a += qmul(s16_b, p16)
  s32_a += qmul(s32_b, q32::ONE)
}
"#;
    check_ok(valid);

    let secret_q16_leak = r#"edition "2027"
s: secret q16
p: q16
fn main() {
  p += qmul(s, q16::ONE)
}
"#;
    reject_code(secret_q16_leak, Code::SecretFlow);

    let secret_q32_leak = r#"edition "2027"
s: secret q32
p: q32
fn main() {
  p += qmul(s, q32::ONE)
}
"#;
    reject_code(secret_q32_leak, Code::SecretFlow);

    let secret_q16_branch = r#"edition "2027"
s: secret q16
p: q16
fn main() {
  if s == 0 {
    p += q16::ONE
  }
}
"#;
    reject_code(secret_q16_branch, Code::SecretControl);

    let secret_to_raw_leak = r#"edition "2027"
s: secret q16
p: i32
fn main() {
  p += q16::to_raw(s)
}
"#;
    reject_code(secret_to_raw_leak, Code::SecretFlow);
}

#[test]
fn fixed_rejects_mixing_raw_ops_div_zero_aliasing_and_bad_casts() {
    let mix_q16_q32 = r#"edition "2027"
a: q16
b: q32
fn main() {
  a += b
}
"#;
    reject_code(mix_q16_q32, Code::TypeMismatch);

    let mix_q16_i32 = r#"edition "2027"
a: q16
x: i32
fn main() {
  a += x
}
"#;
    reject_code(mix_q16_i32, Code::TypeMismatch);

    let mix_q32_i64 = r#"edition "2027"
a: q32
x: i64
fn main() {
  a += x
}
"#;
    reject_code(mix_q32_i64, Code::TypeMismatch);

    let nonzero_lit_q16 = r#"edition "2027"
a: q16
fn main() {
  a += 1
}
"#;
    reject_code(nonzero_lit_q16, Code::TypeMismatch);

    let nonzero_lit_q32 = r#"edition "2027"
a: q32
fn main() {
  a += 1
}
"#;
    reject_code(nonzero_lit_q32, Code::TypeMismatch);

    let qmul_mixed = r#"edition "2027"
a: q16
b: q32
fn main() {
  a += qmul(a, b)
}
"#;
    reject_code(qmul_mixed, Code::TypeMismatch);

    let qmul_raw_int = r#"edition "2027"
a: i32
b: i32
fn main() {
  a += qmul(b, b)
}
"#;
    reject_code(qmul_raw_int, Code::TypeMismatch);

    for bad_op in ["b * c", "b / c", "b / 0", "b % c", "b << 1", "b >> 1"] {
        let src = format!(
            "edition \"2027\"\na: q16\nb: q16\nc: q16\nfn main() {{\n  a += {bad_op}\n}}\n"
        );
        reject_code(&src, Code::TypeMismatch);
    }

    for bad_op in ["b * c", "b / c", "b / 0", "b % c", "b << 1", "b >> 1"] {
        let src = format!(
            "edition \"2027\"\na: q32\nb: q32\nc: q32\nfn main() {{\n  a += {bad_op}\n}}\n"
        );
        reject_code(&src, Code::TypeMismatch);
    }

    let alias_q16 = r#"edition "2027"
a: q16
g: q16
fn main() {
  a += qmul(a, g)
}
"#;
    reject_code(alias_q16, Code::SelfUpdate);

    let alias_q16_zero = r#"edition "2027"
a: q16
fn main() {
  a += qmul(a, 0)
}
"#;
    reject_code(alias_q16_zero, Code::SelfUpdate);

    let alias_q32 = r#"edition "2027"
a: q32
g: q32
fn main() {
  a += qmul(a, g)
}
"#;
    reject_code(alias_q32, Code::SelfUpdate);

    let from_int_oob = r#"edition "2027"
a: q16
fn main() {
  a += q16::from_int(32768)
}
"#;
    reject_code(from_int_oob, Code::TypeMismatch);

    let bad_cast = r#"edition "2027"
a: q16
u: u32
fn main() {
  u += a as u32
}
"#;
    reject_code(bad_cast, Code::TypeMismatch);
}
