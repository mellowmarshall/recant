#![doc = "Edition 2027 source-level `law`/`proof` blocks, purity/visibility checks, and Edition 2026 gate regression tests."]

use crate::check_harness::{TempDir, check_ok, parse_temp, reject_code};
use recant_ast::diag::Code;

#[test]
fn law_and_proof_valid_local_and_cross_module() {
    let local = r#"edition "2027"
x: u32
y: u32
v: simd<u32, 4>
a: q16
b: q16

fn xor_mix(p: &mut u32, q: &u32) {
  p ^= q
}

fn lift16(l: &mut q16, r: &q16) {
  l += qmul(r, q16::from_raw(32768))
}

law involution(p: &mut u32, q: &u32) {
  cant xor_mix(p, q)
  cant xor_mix(p, q)
}

law simd_rot_id(vec: &mut simd<u32, 4>) {
  rotl_lanes(vec, 2)
  rotr_lanes(vec, 2)
}

proof xor_roundtrip for xor_mix(p: &mut u32, q: &u32) {
  local snap: u32 = p {
    cant xor_mix(p, q)
    recant xor_mix(p, q)
    assert p == snap
  } delocal snap = p
}

proof lift16_roundtrip for lift16(l: &mut q16, r: &q16) {
  local snap: i32 = q16::to_raw(l) {
    cant lift16(l, r)
    recant lift16(l, r)
    assert q16::to_raw(l) == snap
  } delocal snap = q16::to_raw(l)
}

law burn_opt_in(p: &mut u32) needs [Burn] fails [Horizon] {
  burn p
}

fn main() {
  cant involution(&mut x, &y)
  cant simd_rot_id(&mut v)
  cant xor_roundtrip(&mut x, &y)
  cant lift16_roundtrip(&mut a, &b)
}
"#;
    check_ok(local);

    let dir = TempDir::new("law-proof-vis");
    dir.write(
        "lib.rc",
        r#"edition "2027"
pub fn step(x: &mut u32) {
  x += 1
}
fn secret_step(x: &mut u32) {
  x += 1
}
"#,
    );
    let ok_main = dir.write(
        "ok.rc",
        r#"edition "2027"
import "lib.rc"
x: u32
proof step_roundtrip for step(v: &mut u32) {
  cant step(v)
  recant step(v)
}
fn main() {
  cant step_roundtrip(&mut x)
}
"#,
    );
    parse_temp(&ok_main).unwrap();

    let priv_main = dir.write(
        "priv.rc",
        r#"edition "2027"
import "lib.rc"
x: u32
proof bad_priv for secret_step(v: &mut u32) {
  skip
}
fn main() {
  cant bad_priv(&mut x)
}
"#,
    );
    let ds = parse_temp(&priv_main).expect_err("private proof target must fail");
    assert!(
        ds.iter().any(|d| d.code == Code::PrivateItem),
        "expected PrivateItem, got {ds:?}"
    );
}

#[test]
fn law_and_proof_refuse_missing_targets_burn_effects_and_irreversibility() {
    let missing_target = r#"edition "2027"
proof p for nope(x: &mut u32) {
  skip
}
fn main() {
  skip
}
"#;
    reject_code(missing_target, Code::UnknownProcedure);

    let target_main = r#"edition "2027"
proof p for main() {
  skip
}
fn main() {
  skip
}
"#;
    reject_code(target_main, Code::UnknownProcedure);

    let law_named_main = r#"edition "2027"
law main() {
  skip
}
fn main() {
  skip
}
"#;
    reject_code(law_named_main, Code::Duplicate);

    let dup_law = r#"edition "2027"
law same() {
  skip
}
law same() {
  skip
}
fn main() {
  skip
}
"#;
    reject_code(dup_law, Code::Duplicate);

    let law_default_zero_burn = r#"edition "2027"
x: u32
law burns(v: &mut u32) {
  burn v
}
fn main() {
  skip
}
"#;
    reject_code(law_default_zero_burn, Code::UndeclaredCapability);

    let law_transitive_burn = r#"edition "2027"
x: u32
fn helper(v: &mut u32) needs [Burn] fails [Horizon] {
  burn v
}
law calls_burn(v: &mut u32) {
  cant helper(v)
}
fn main() {
  skip
}
"#;
    reject_code(law_transitive_burn, Code::UndeclaredCapability);

    let proof_forbids_burn_need = r#"edition "2027"
fn ok_fn(v: &mut u32) {
  v += 1
}
proof bad_burn for ok_fn(v: &mut u32) needs [Burn] {
  skip
}
fn main() {
  skip
}
"#;
    reject_code(proof_forbids_burn_need, Code::UndeclaredCapability);

    let proof_forbids_horizon_fail = r#"edition "2027"
fn ok_fn(v: &mut u32) {
  v += 1
}
proof bad_horizon for ok_fn(v: &mut u32) fails [Horizon] {
  skip
}
fn main() {
  skip
}
"#;
    reject_code(proof_forbids_horizon_fail, Code::UndeclaredTrap);

    let proof_target_burns = r#"edition "2027"
fn burner(v: &mut u32) needs [Burn] fails [Horizon] {
  burn v
}
proof bad_target for burner(v: &mut u32) {
  skip
}
fn main() {
  skip
}
"#;
    reject_code(proof_target_burns, Code::UndeclaredCapability);

    let proof_missing_target_trap = r#"edition "2027"
fn checked_step(v: &mut u32) fails [Assert] {
  assert v == 0
  v += 1
}
proof bad_compat for checked_step(v: &mut u32) {
  skip
}
fn main() {
  skip
}
"#;
    reject_code(proof_missing_target_trap, Code::UndeclaredTrap);

    let proof_with_matching_trap = r#"edition "2027"
x: u32
fn checked_step(v: &mut u32) fails [Assert] {
  assert v == 0
  v += 1
}
proof ok_compat for checked_step(v: &mut u32) fails [Assert] {
  cant checked_step(v)
  recant checked_step(v)
}
fn main() {
  cant ok_compat(&mut x)
}
"#;
    check_ok(proof_with_matching_trap);

    let irreversible_law = r#"edition "2027"
law bad_l1(v: &mut u32) {
  v += v
}
fn main() {
  skip
}
"#;
    reject_code(irreversible_law, Code::SelfUpdate);
}

#[test]
fn edition_2026_rejects_simd_fixed_and_law_proof() {
    let cases = [
        "edition \"2026\"\nsimd<u32, 4> v\nprocedure main\n  skip\n",
        "edition \"2026\"\nx: q16\nprocedure main\n  skip\n",
        "edition \"2026\"\nx: q32\nprocedure main\n  skip\n",
        "edition \"2026\"\narray q16 a[4]\nprocedure main\n  skip\n",
        "edition \"2026\"\nx\ny\nprocedure main\n  x += qmul(y, y)\n",
        "edition \"2026\"\nx\nprocedure main\n  x += q16::from_raw(1)\n",
        "edition \"2026\"\narray a[4]\nprocedure main\n  a += splat(1)\n",
        "edition \"2026\"\narray a[4]\nprocedure main\n  rotl_lanes(a, 1)\n",
        "edition \"2026\"\narray a[4]\nprocedure main\n  rotr_lanes(a, 1)\n",
        "edition \"2026\"\narray a[4]\nprocedure main\n  swap_lanes(a, 0, 1)\n",
        "edition \"2026\"\narray a[4]\nprocedure main\n  swap(a[0], a[1])\n",
        "edition \"2026\"\nlaw id()\n  skip\nprocedure main\n  skip\n",
        "edition \"2026\"\nprocedure step\n  skip\nproof p for step()\n  skip\nprocedure main\n  skip\n",
    ];
    for src in cases {
        let ds = reject_code(src, Code::Syntax);
        assert!(
            ds.iter().any(|d| d.message.contains("edition 2027")),
            "expected clear edition 2027 gate message for:\n{src}\ngot: {ds:?}"
        );
    }

    let valid_ed2026 = r#"edition "2026"
simd
limit
q32 x
secret q16
array q16_arr[4]
a
b

procedure swap(p, q)
  p <=> q

procedure qmul(p)
  p += 1

procedure splat(p)
  p += 1

procedure rotl_lanes(p)
  p += 1

procedure rotr_lanes(p)
  p += 1

procedure swap_lanes(p)
  p += 1

procedure main
  if simd < limit then
    skip
  fi simd < limit;
  call swap(a, b);
  call qmul(x);
  call splat(x);
  call rotl_lanes(x);
  call rotr_lanes(x);
  call swap_lanes(x);
  local q16_loc = 0 do
    q16_loc += 1;
    q16_loc -= 1
  delocal q16_loc = 0
"#;
    check_ok(valid_ed2026);

    let valid_ed2026_q16_arr = r#"edition "2026"
array q16[4]
procedure main
  q16[0] += 1
"#;
    check_ok(valid_ed2026_q16_arr);

    let valid_ed2026_local_q16 = r#"edition "2026"
procedure main
  local q16 = 0 do
    q16 += 1;
    q16 -= 1
  delocal q16 = 0
"#;
    check_ok(valid_ed2026_local_q16);
}
