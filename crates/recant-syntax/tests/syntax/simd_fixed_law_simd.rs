#![doc = "Edition 2027 portable reversible SIMD lane vector (`simd<T, N>`) syntax, typing, generics, traits, and Law L8 tests."]

use crate::check_harness::{check_ok, reject_code};
use recant_ast::diag::Code;

#[test]
fn simd_valid_lane_types_widths_and_operations() {
    let src = r#"edition "2027"
v_u8: simd<u8, 2>
w_u8: simd<u8, 2>
v_i8: simd<i8, 4>
v_u16: simd<u16, 8>
v_i16: simd<i16, 16>
v_u32: simd<u32, 4>
w_u32: simd<u32, 4>
v_i32: simd<i32, 8>
k: u32
idx: u32
out: u32

fn main() {
  v_u8 += w_u8
  v_u8 -= w_u8
  v_u8 ^= splat(3)
  v_i8 += splat(-2)
  v_u16 ^= splat(5)
  v_i16 -= splat(1)
  v_u32 += w_u32
  v_u32 += splat(k)
  v_u32[1] += 7
  out += v_u32[idx]
  swap(v_u32[0], v_u32[3])
  swap_lanes(v_u32, 0, 2)
  swap_lanes(v_u32, idx, 1)
  rotl_lanes(v_u32, 1)
  rotr_lanes(v_u32, 1)
  rotl_lanes(v_i32, k)
  rotr_lanes(v_i32, k)
}
"#;
    check_ok(src);
}

#[test]
fn simd_generics_traits_aliases_locals_and_structs() {
    let src = r#"edition "2027"
pub trait LaneMix {
  const BIAS: u32;
  fn mix(&mut self);
}

type Vec4 = simd<u32, 4>

struct SimdBox<const N: usize> {
  lanes: simd<u32, N>,
}

struct SimdPair<T, const N: usize> {
  a: simd<T, N>,
  b: simd<T, N>,
}

struct PlainBox {
  lanes: [u32; 4],
}

box4: SimdBox<4>
pair8: SimdPair<u16, 8>
plain: PlainBox
alias_v: Vec4

impl LaneMix for simd<u32, 4> {
  const BIAS: u32 = 9
  fn mix(&mut self) {
    self += splat(Self::BIAS)
    rotl_lanes(self, 1)
  }
}

fn add_generic<T, const N: usize>(dst: &mut simd<T, N>, src: &simd<T, N>) {
  dst += src
}

fn rot_const<const N: usize>(v: &mut simd<u32, N>) {
  rotl_lanes(v, 1)
  rotr_lanes(v, 1)
}

fn run_mix<T: LaneMix>(x: &mut T) {
  cant x.mix()
}

fn touch_plain(p: &mut PlainBox, s: &mut SimdBox<4>) {
  p.lanes[0] += 1
  s.lanes += splat(2)
}

fn main() {
  cant add_generic(&mut pair8.a, &pair8.b)
  cant rot_const(&mut box4.lanes)
  cant run_mix(&mut alias_v)
  cant touch_plain(&mut plain, &mut box4)
  local tmp: simd<u32, 4> {
    tmp += alias_v
    rotl_lanes(tmp, 2)
    rotr_lanes(tmp, 2)
    tmp -= alias_v
  } delocal tmp
}
"#;
    check_ok(src);
}

#[test]
fn simd_secret_taint_propagation_and_law_l8_guards() {
    let valid = r#"edition "2027"
a: secret simd<u32, 4>
b: simd<secret u32, 4>
k: secret u32
pub_k: u32

fn main() {
  a += b
  a ^= splat(k)
  a -= splat(pub_k)
  swap(a[0], a[2])
  swap_lanes(a, 1, 3)
  rotl_lanes(a, 1)
  rotr_lanes(a, pub_k)
}
"#;
    check_ok(valid);

    let secret_flow = r#"edition "2027"
s: secret simd<u32, 4>
p: u32
fn main() {
  p += s[0]
}
"#;
    reject_code(secret_flow, Code::SecretFlow);

    let inner_secret_flow = r#"edition "2027"
s: simd<secret u16, 4>
p: u16
fn main() {
  p += s[1]
}
"#;
    reject_code(inner_secret_flow, Code::SecretFlow);

    let secret_splat_to_pub = r#"edition "2027"
p: simd<u32, 4>
k: secret u32
fn main() {
  p += splat(k)
}
"#;
    reject_code(secret_splat_to_pub, Code::SecretFlow);

    let secret_rot_count = r#"edition "2027"
v: simd<u32, 4>
s: secret u32
fn main() {
  rotl_lanes(v, s)
}
"#;
    reject_code(secret_rot_count, Code::SecretOperation);

    let secret_swap_idx = r#"edition "2027"
v: simd<u32, 4>
s: secret u32
fn main() {
  swap_lanes(v, s, 1)
}
"#;
    reject_code(secret_swap_idx, Code::SecretAddress);

    let secret_branch = r#"edition "2027"
v: simd<secret u32, 4>
out: u32
fn main() {
  if v[0] == 0 {
    out += 1
  }
}
"#;
    reject_code(secret_branch, Code::SecretControl);
}

#[test]
fn simd_rejects_invalid_types_widths_aliasing_and_array_mixing() {
    for bad_ty in ["bool", "u64", "i64", "q16", "q32"] {
        let src = format!("edition \"2027\"\nv: simd<{bad_ty}, 4>\nfn main() {{\n  skip\n}}\n");
        reject_code(&src, Code::TypeMismatch);
    }

    for bad_n in [0u32, 1, 3, 5, 6, 12, 32] {
        let src = format!("edition \"2027\"\nv: simd<u32, {bad_n}>\nfn main() {{\n  skip\n}}\n");
        reject_code(&src, Code::ArraySize);
    }

    let self_add = r#"edition "2027"
v: simd<u32, 4>
fn main() {
  v += v
}
"#;
    reject_code(self_add, Code::SelfUpdate);

    let self_splat = r#"edition "2027"
v: simd<u32, 4>
fn main() {
  v += splat(v[0])
}
"#;
    reject_code(self_splat, Code::SelfUpdate);

    let self_swap = r#"edition "2027"
v: simd<u32, 4>
fn main() {
  swap(v[2], v[2])
}
"#;
    reject_code(self_swap, Code::SelfSwap);

    let oob_lane = r#"edition "2027"
v: simd<u32, 4>
fn main() {
  swap_lanes(v, 0, 4)
}
"#;
    reject_code(oob_lane, Code::ArraySize);

    let mix_update = r#"edition "2027"
v: simd<u32, 4>
a: [u32; 4]
fn main() {
  v += a
}
"#;
    reject_code(mix_update, Code::TypeMismatch);

    let pass_array_to_simd = r#"edition "2027"
a: [u32; 4]
fn take_simd(v: &mut simd<u32, 4>) {
  rotl_lanes(v, 1)
}
fn main() {
  cant take_simd(&mut a)
}
"#;
    reject_code(pass_array_to_simd, Code::TypeMismatch);

    let pass_simd_to_array = r#"edition "2027"
v: simd<u32, 4>
fn take_arr(a: &mut [u32; 4]) {
  a[0] += 1
}
fn main() {
  cant take_arr(&mut v)
}
"#;
    reject_code(pass_simd_to_array, Code::TypeMismatch);

    let same_field_name_disambiguation = r#"edition "2027"
struct HasSimd { data: simd<u32, 4> }
struct HasArray { data: [u32; 4] }
s_simd: HasSimd
s_arr: HasArray

fn take_simd(v: &mut simd<u32, 4>) {
  rotl_lanes(v, 1)
}

fn bad_forward(p: &mut HasArray) {
  cant take_simd(&mut p.data)
}

fn main() {
  cant bad_forward(&mut s_arr)
  s_simd.data += splat(1)
}
"#;
    reject_code(same_field_name_disambiguation, Code::TypeMismatch);

    let splat_on_plain_array = r#"edition "2027"
a: [u32; 4]
fn main() {
  a += splat(1)
}
"#;
    reject_code(splat_on_plain_array, Code::TypeMismatch);
}
