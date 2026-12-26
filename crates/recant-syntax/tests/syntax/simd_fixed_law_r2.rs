#![doc = "Regression tests for Wave 2B R1 review fixes: nested SIMD, fixed-point runtime/const edges, generic law/proof, imports, and tuples."]

use crate::check_harness::{TempDir, check_ok, parse_temp, reject_code};
use recant_ast::diag::Code;

#[test]
fn nested_simd_arrays_generic_wraps_and_local_simd_aliases_preserve_secret_and_validate() {
    let valid = r#"edition "2027"
type Vec4 = simd<u32, 4>
type ArrSimd = [simd<u32, 4>; 2]
struct Wrap<T> { a: [T; 2] }

arr: [simd<u32, 4>; 2]
arr_alias: ArrSimd
wrapped: Wrap<simd<u32, 4>>
sarr: [simd<secret u32, 4>; 2]
swrap: Wrap<simd<secret u32, 4>>
s_out: secret u32

fn main() {
  arr[0][1] += 3
  arr_alias[1][2] += 4
  wrapped.a[0][3] += 5
  s_out += sarr[0][1]
  s_out += swrap.a[1][0]
  local v: Vec4 {
    v += splat(2)
    rotl_lanes(v, 1)
    rotr_lanes(v, 1)
    v -= splat(2)
  } delocal v
}
"#;
    check_ok(valid);

    let secret_arr_leak = r#"edition "2027"
arr: [simd<secret u32, 4>; 2]
pub_out: u32
fn main() {
  pub_out += arr[0][1]
}
"#;
    reject_code(secret_arr_leak, Code::SecretFlow);

    let generic_secret_simd_leak = r#"edition "2027"
struct Wrap<T> { a: [T; 2] }
w: Wrap<simd<secret u32, 4>>
pub_out: u32
fn main() {
  pub_out += w.a[0][0]
}
"#;
    reject_code(generic_secret_simd_leak, Code::SecretFlow);

    let generic_secret_q16_tuple_leak = r#"edition "2027"
struct TupleWrap<T> { p: ([T; 2], u32) }
tw: TupleWrap<secret q16>
pub_out: q16
fn main() {
  pub_out += tw.p.0[0]
}
"#;
    reject_code(generic_secret_q16_tuple_leak, Code::SecretFlow);

    let local_secret_alias_leak = r#"edition "2027"
type SVec4 = secret simd<u32, 4>
pub_out: u32
fn main() {
  local v: SVec4 {
    pub_out += v[0]
  } delocal v
}
"#;
    reject_code(local_secret_alias_leak, Code::SecretFlow);

    let bad_nested_width = r#"edition "2027"
arr: [simd<u32, 3>; 2]
fn main() {
  arr[0][0] += 1
}
"#;
    reject_code(bad_nested_width, Code::ArraySize);

    let bad_alias_width = r#"edition "2027"
type BadArr = [simd<u32, 3>; 2]
fn main() {
  skip
}
"#;
    reject_code(bad_alias_width, Code::ArraySize);
}

#[test]
fn fixed_point_range_guards_const_and_const_fn_restrictions_and_div_wording() {
    let valid = r#"edition "2027"
const Z16: q16 = 0
const Z32: q32 = 0
const ARR: [q16; 2] = [0, q16::ONE]
const MIN16: q16 = q16::from_raw(-2147483648)
const MIN32_INT: q32 = q32::from_int(-2147483648)
const HALF32: q32 = q32::from_raw(2147483648)

a: q16
b: q32
fn main() {
  a += MIN16
  a += q16::from_raw(-2147483648)
  b += MIN32_INT
  b += q32::from_int(-2147483648)
  b += q32::from_raw(2147483648)
  a += ARR[1]
  a += Z16
  b += Z32
}
"#;
    check_ok(valid);

    let rejected_cases = [
        "edition \"2027\"\na: q16\nfn main() { a += q16::from_int(4294967295) }\n",
        "edition \"2027\"\nconst C: q16 = q16::from_int(4294967295)\nfn main() { skip }\n",
        "edition \"2027\"\nb: q32\nfn main() { b += q32::from_int(3000000000) }\n",
        "edition \"2027\"\nconst C: q32 = q32::from_int(3000000000)\nfn main() { skip }\n",
        "edition \"2027\"\nb: q32\nfn main() { b += q32::from_int(-2147483649) }\n",
        "edition \"2027\"\na: q16\nfn main() { a += q16::from_raw(2147483648) }\n",
        "edition \"2027\"\nconst C: q16 = q16::from_raw(2147483648)\nfn main() { skip }\n",
        "edition \"2027\"\nb: q32\nfn main() { b += q32::from_raw(9223372036854775808) }\n",
        "edition \"2027\"\nconst C: q32 = q32::from_raw(9223372036854775808)\nfn main() { skip }\n",
        "edition \"2027\"\nconst X: q16 = 5\nfn main() { skip }\n",
        "edition \"2027\"\nconst Y: q32 = 42\nfn main() { skip }\n",
        "edition \"2027\"\nconst A: [q16; 2] = [1, 2]\nfn main() { skip }\n",
        "edition \"2027\"\nconst A: i32 = 42\nconst B: q16 = A\nfn main() { skip }\n",
        "edition \"2027\"\nconst C: q16 = q16::ONE\nconst D: i32 = C\nfn main() { skip }\n",
        "edition \"2027\"\nconst X: q16 = q16::ONE * q16::ONE\nfn main() { skip }\n",
        "edition \"2027\"\nconst X: q16 = q16::ONE /$ q16::ONE\nfn main() { skip }\n",
        "edition \"2027\"\nconst X: q16 = q16::ONE << 1\nfn main() { skip }\n",
        "edition \"2027\"\nconst X: q16 = ~q16::ONE\nfn main() { skip }\n",
        "edition \"2027\"\nconst fn f() -> q16 { return 5 }\nconst X: q16 = f()\nfn main() { skip }\n",
        "edition \"2027\"\nconst fn f() -> u32 { return q16::ONE as u32 }\nconst X: u32 = f()\nfn main() { skip }\n",
        "edition \"2027\"\nconst fn f() -> q16 { return 5 as q16 }\nconst X: q16 = f()\nfn main() { skip }\n",
        "edition \"2027\"\nconst fn f(a: q16, b: q16) -> q16 { return a * b }\nfn main() { skip }\n",
        "edition \"2027\"\nconst fn f(x: u32) -> q16 { return q16::from_raw(x) }\nfn main() { skip }\n",
        "edition \"2027\"\nconst fn f(x: i32) -> i32 { return q16::to_raw(x) }\nfn main() { skip }\n",
    ];
    for src in rejected_cases {
        let ds = recant_syntax::parse_checked(src).expect_err(src);
        assert!(
            ds.iter()
                .any(|d| matches!(d.code, Code::TypeMismatch | Code::InvalidConst)),
            "expected TypeMismatch/InvalidConst for:\n{src}\ngot: {ds:?}"
        );
    }

    let zero_dividend = r#"edition "2027"
a: q16
b: q16
fn main() {
  a += 0 /$ b
}
"#;
    let ds = reject_code(zero_dividend, Code::TypeMismatch);
    assert!(
        ds.iter().all(|d| !d.message.contains("division by zero")),
        "0 /$ b must not report division by zero: {ds:?}"
    );
}

#[test]
fn generic_law_proof_purity_fails_horizon_and_proof_cycles() {
    let valid_generic = r#"edition "2027"
x: u32
fn inc<T>(v: &mut T) {
  v += 1
}
law id_gen<T>(v: &mut T) {
  cant inc(v)
  recant inc(v)
}
proof inc_inv for inc(v: &mut u32) {
  cant inc(v)
  recant inc(v)
}
fn main() {
  cant id_gen(&mut x)
  cant inc_inv(&mut x)
}
"#;
    check_ok(valid_generic);

    let generic_burn_law_uncalled = r#"edition "2027"
law bad<T>(x: &mut T) {
  burn x
}
fn main() { skip }
"#;
    reject_code(generic_burn_law_uncalled, Code::UndeclaredCapability);

    let generic_burn_law_called = r#"edition "2027"
x: u32
law bad<T>(v: &mut T) {
  burn v
}
fn main() {
  cant bad(&mut x)
}
"#;
    reject_code(generic_burn_law_called, Code::UndeclaredCapability);

    let const_generic_burn_law = r#"edition "2027"
v: simd<u32, 4>
x: u32
law bad_c<const N: usize>(vec: &mut simd<u32, N>, a: &mut u32) {
  rotl_lanes(vec, 1)
  burn a
}
fn main() {
  cant bad_c(&mut v, &mut x)
}
"#;
    reject_code(const_generic_burn_law, Code::UndeclaredCapability);

    let generic_burn_proof = r#"edition "2027"
fn ok_fn(x: &mut u32) { x += 1 }
proof bad_p for ok_fn<T>(x: &mut T) needs [Burn] {
  burn x
}
fn main() { skip }
"#;
    reject_code(generic_burn_proof, Code::UndeclaredCapability);

    let proof_of_generic_burner = r#"edition "2027"
fn burn_gen<T>(x: &mut T) needs [Burn] fails [Horizon] {
  burn x
}
proof p for burn_gen(x: &mut u32) {
  skip
}
fn main() { skip }
"#;
    reject_code(proof_of_generic_burner, Code::UndeclaredCapability);

    let law_fails_horizon_no_burn_need = r#"edition "2027"
x: u32
law bad_h(v: &mut u32) fails [Horizon] {
  burn v
}
fn main() { skip }
"#;
    reject_code(law_fails_horizon_no_burn_need, Code::UndeclaredCapability);

    let self_target_proof = r#"edition "2027"
proof p for p(x: &mut u32) {
  skip
}
fn main() { skip }
"#;
    reject_code(self_target_proof, Code::UnknownProcedure);

    let cyclic_proofs = r#"edition "2027"
proof a for b(x: &mut u32) {
  skip
}
proof b for a(x: &mut u32) {
  skip
}
fn main() { skip }
"#;
    reject_code(cyclic_proofs, Code::UnknownProcedure);
}

#[test]
fn simd_imports_tuples_local_generic_inference_swap_single_eval_and_aliased_law_imports() {
    let tuple_and_local_generic = r#"edition "2027"
trait Mix4 {
  fn bump(&mut self);
}
pair: (simd<u32, 4>, u32)
b: simd<u32, 4>
impl Mix4 for simd<u32, 4> {
  fn bump(&mut self) {
    self += splat(1)
  }
}
fn add_simd<T, const N: usize>(dst: &mut simd<T, N>, src: &simd<T, N>) {
  dst += src
}

fn main() {
  pair.0 += splat(3)
  rotl_lanes(pair.0, 1)
  local a: simd<u32, 4> {
    cant add_simd(&mut a, &b)
    cant a.bump()
    a -= splat(1)
    a -= b
  } delocal a
}
"#;
    check_ok(tuple_and_local_generic);

    let tuple_bad_width = r#"edition "2027"
pair: (simd<u32, 3>, u32)
fn main() { skip }
"#;
    reject_code(tuple_bad_width, Code::ArraySize);

    let tuple_simd_to_array = r#"edition "2027"
pair: (simd<u32, 4>, u32)
fn take_arr(a: &mut [u32; 4]) { a[0] += 1 }
fn main() {
  cant take_arr(&mut pair.0)
}
"#;
    reject_code(tuple_simd_to_array, Code::TypeMismatch);

    let single_swap_diag = r#"edition "2027"
v: simd<u32, 4>
s: secret u32
fn main() {
  swap(v[s], v[0])
}
"#;
    let ds = reject_code(single_swap_diag, Code::SecretAddress);
    let sec_addr_count = ds.iter().filter(|d| d.code == Code::SecretAddress).count();
    assert_eq!(
        sec_addr_count, 1,
        "swap(v[s], v[0]) duplicated SecretAddress: {ds:?}"
    );

    let dir = TempDir::new("simd-law-imports-r2");
    dir.write(
        "simd_struct.rc",
        r#"edition "2027"
pub struct Holder {
  v: simd<u32, 4>,
}
"#,
    );
    let ok_struct_root = dir.write(
        "ok_struct.rc",
        r#"edition "2027"
import "simd_struct.rc"
h: Holder
fn main() {
  h.v += splat(2)
  rotl_lanes(h.v, 1)
}
"#,
    );
    parse_temp(&ok_struct_root).unwrap();

    let bad_struct_root = dir.write(
        "bad_struct.rc",
        r#"edition "2027"
import "simd_struct.rc"
h: Holder
fn take_arr(a: &mut [u32; 4]) { a[0] += 1 }
fn main() {
  cant take_arr(&mut h.v)
}
"#,
    );
    let ds = parse_temp(&bad_struct_root).expect_err("imported SIMD struct passed as array");
    assert!(ds.iter().any(|d| d.code == Code::TypeMismatch), "{ds:?}");

    dir.write(
        "bad_imp_proc.rc",
        r#"edition "2027"
fn take_simd(v: &mut simd<u32, 4>) {
  rotl_lanes(v, 1)
}
pub fn bad_caller(a: &mut [u32; 4]) {
  cant take_simd(a)
}
"#,
    );
    let bad_imp_root = dir.write(
        "bad_imp_root.rc",
        r#"edition "2027"
import "bad_imp_proc.rc"
arr: [u32; 4]
fn main() {
  cant bad_caller(&mut arr)
}
"#,
    );
    let ds = parse_temp(&bad_imp_root).expect_err("imported proc SIMD/array mix must fail");
    assert!(ds.iter().any(|d| d.code == Code::TypeMismatch), "{ds:?}");

    dir.write(
        "aliased_law.rc",
        r#"edition "2027"
pub fn step(x: &mut u32) {
  x += 1
}
pub law step_id(x: &mut u32) {
  cant step(x)
  recant step(x)
}
pub proof step_ok for step(x: &mut u32) {
  cant step(x)
  recant step(x)
}
"#,
    );
    let aliased_root = dir.write(
        "aliased_root.rc",
        r#"edition "2027"
import "aliased_law.rc" as lib
x: u32
proof root_ok for lib::step(v: &mut u32) {
  cant lib::step(v)
  recant lib::step(v)
}
fn main() {
  cant lib::step_id(&mut x)
  cant lib::step_ok(&mut x)
  cant root_ok(&mut x)
}
"#,
    );
    parse_temp(&aliased_root).unwrap();
}
