use crate::selfhost_emit::emitted;
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

fn refused(src: &str, parity: bool) {
    let f = Temp::with("rejected.rc", src);
    if parity {
        let result = recant(&["check".as_ref(), f.path().as_os_str()]);
        assert_eq!(result.code, Exit::Diagnostics, "Stage 0 accepted {src}");
    }
    assert!(emitted(f.path()).is_none(), "Stage 1 accepted {src}");
}

fn reject_both(cases: &[&str]) {
    for src in cases {
        refused(&format!("edition \"2027\"\n{src}\n"), true);
    }
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn fixed_requires_explicit_width_and_scale() {
    reject_both(&[
        "a: q16\nb: i32\nfn main() { a += b }",
        "a: q16\nb: i32\nfn main() { b += a }",
        "a: q32\nb: q16\nfn main() { a -= b }",
        "a: i32\nb: i32\nfn main() { a += qmul(b, b) }",
        "a: q16\nb: q16\nc: i32\nfn main() { a += qmul(b, c) }",
        "a: i32\nfn f(b: &mut q16) { skip }\nfn main() { cant f(&mut a) }",
        "a: i32\nb: i32\nfn main() { b += q16::to_raw(a) }",
        "a: q32\nfn main() { a += q32::from_raw(9223372036854775808) }",
        "a: q16\nb: q16\nfn main() { a += q16::from_raw(b) }",
        "const K: q16 = 42\na: q16\nfn main() { a += K }",
        "a: secret q32\nb: i64\nfn main() { b += q32::to_raw(a) }",
    ]);
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn reject_invalid_lane_count_and_shape() {
    reject_both(&[
        "v: simd<u32, 3>\nfn main() { skip }",
        "v: simd<u32, 1>\nfn main() { skip }",
        "v: simd<u32, 32>\nfn main() { skip }",
        "v: simd<u64, 4>\nfn main() { skip }",
        "v: simd<i32, 2>\nw: simd<u32, 2>\nfn main() { v += w }",
        "v: simd<u32, 2>\nw: simd<u32, 4>\nfn main() { v ^= w }",
        "v: simd<u32, 2>\nfn main() { swap_lanes(v, 0, 0) }",
        "v: simd<u32, 4>\nfn main() { swap(v[2], v[1 + 1]) }",
        "v: simd<u32, 4>\nfn main() { swap(v, v) }",
        "v: [u32; 4]\nfn f(w: &simd<u32, 4>) { skip }\nfn main() { cant f(&v) }",
    ]);
    reject_both(&[
        "v: simd<u32, 4>\nfn main() { swap_lanes(v, 0, 4) }",
        "v: simd<u32, 4>\nfn main() { rotl_lanes(v, v[0]) }",
        "v: simd<u32, 4>\nfn main() { rotr_lanes(v, v[0]) }",
        "v: simd<u32, 4>\nfn main() { swap_lanes(v, v[0], 2) }",
        "v: simd<u32, 4>\nfn main() { v += splat(v[1]) }",
    ]);
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn reject_secret_lanes_in_control_or_addresses() {
    reject_both(&[
        "v: [simd<secret u32, 4>; 2]\nx: u32\nfn main() { if v[0][1] == 0 { x += 1 } }",
        "v: [simd<secret u32, 4>; 2]\nx: [u32; 4]\nfn main() { x[v[0][1]] += 1 }",
        "v: simd<secret u32, 4>\nx: u32\nlaw bad() { if v[1] == 0 { x += 1 } }\nfn main() { skip }",
        "v: secret simd<u32, 4>\nx: u32\nfn main() { x ^= v[0] }",
    ]);
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn refuse_burning_laws_and_proof_targets() {
    reject_both(&[
        "x: u32\nlaw bad() { burn x }\nfn main() { skip }",
        "x: u32\nfn erase() { burn x }\nlaw bad() { cant erase() }\nfn main() { skip }",
        "x: u32\nfn erase() { burn x }\nproof bad for erase() { skip }\nfn main() { skip }",
        "x: u32\nfn f() { skip }\nproof bad for f() { burn x }\nfn main() { skip }",
        "x: u32\nfn f() { skip }\nproof bad for f() needs [Burn] { skip }\nfn main() { skip }",
        "x: u32\nfn f() { skip }\nproof bad for f() fails [Horizon] { skip }\nfn main() { skip }",
        "x: u32\nfn target() needs [Memory] { skip }\nproof bad for target() needs [] { skip }\nfn main() { skip }",
        "x: u32\nproof bad for missing() { skip }\nfn main() { skip }",
    ]);
    reject_both(&[
        "proof p() { skip }\nfn main() { skip }",
        "x: u32\nlaw bad() fails [Horizon] { burn x }\nfn main() { skip }",
    ]);
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn fixed_shifts_rotations_and_lanes_are_invalid() {
    for ty in ["q16", "q32"] {
        for op in ["<<", ">>", ">>$"] {
            reject_both(&[&format!("x: {ty}\ny: {ty}\nfn main() {{ x += y {op} 1 }}")]);
        }
        reject_both(&[
            &format!("v: simd<{ty}, 4>\nfn main() {{ skip }}"),
            &format!("x: {ty}\nfn main() {{ x rotl= 0 }}"),
            &format!("x: {ty}\nfn main() {{ x rotr= 0 }}"),
        ]);
    }
    reject_both(&["type F16 = q16\nx: F16\ny: i32\nfn main() { x += y }"]);
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn vector_rhs_must_end_at_the_statement_boundary() {
    for rhs in ["w + 1", "splat(1) + 2", "w ^ 2", "splat(3) as u32"] {
        reject_both(&[&format!(
            "v: simd<u32, 4>\nw: simd<u32, 4>\nfn main() {{ v += {rhs} }}"
        )]);
    }
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn edition_2026_refuses_new_forms() {
    for body in [
        "x: q16\nprocedure main\n  skip",
        "x: q32\nprocedure main\n  skip",
        "v: simd<u32, 4>\nprocedure main\n  skip",
        "x\nlaw example() { skip }\nprocedure main\n  skip",
    ] {
        refused(&format!("edition \"2026\"\n{body}\n"), true);
    }
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn declaration_capacity_overflow_refuses_cleanly() {
    let mut source = String::from("edition \"2027\"\n");
    for i in 0..1024 {
        source.push_str(&format!("v{i}: q16\n"));
    }
    source.push_str("fn main() { skip }\n");
    refused(&source, false);
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn literal_ranges_match_for_constants_and_runtime_calls() {
    for (ty, method, value) in [
        ("q16", "from_int", "32768"),
        ("q16", "from_int", "-32769"),
        ("q16", "from_int", "4294967295"),
        ("q32", "from_int", "3000000000"),
        ("q32", "from_int", "-2147483649"),
        ("q32", "from_int", "((-2147483649))"),
        ("q16", "from_raw", "2147483648"),
        ("q32", "from_raw", "9223372036854775808"),
    ] {
        reject_both(&[
            &format!("const C: {ty} = {ty}::{method}({value})\nfn main() {{ skip }}"),
            &format!("a: {ty}\nfn main() {{ a += {ty}::{method}({value}) }}"),
        ]);
    }
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn fixed_constants_retain_nominal_types() {
    reject_both(&[
        "const A: q16 = q16::from_raw(1)\nconst B: i32 = A\nfn main() { skip }",
        "const A: i32 = 42\nconst B: q16 = A\nfn main() { skip }",
        "const A: q16 = q16::from_raw(2) * q16::from_raw(3)\nfn main() { skip }",
        "const A: q16 = q16::ONE /$ q16::ONE\nfn main() { skip }",
        "const A: q32 = q32::ONE << 2\nfn main() { skip }",
        "const A: q16 = ~q16::ONE\nfn main() { skip }",
        "const A: [q16; 2] = [0, 3]\nfn main() { skip }",
        "x: q16\ny: u32\nfn main() { y += x as u32 }",
        "x: q32\ny: i32\nfn main() { x += y as q32 }",
    ]);
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn lane_rotation_needs_an_unsigned_amount() {
    reject_both(&[
        "v: simd<u32, 4>\nk: i32\nfn main() { rotl_lanes(v, k) }",
        "v: simd<u32, 4>\nk: u64\nfn main() { rotr_lanes(v, k) }",
    ]);
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn constant_functions_require_fixed_operands_and_results() {
    reject_both(&[
        "const fn f() -> q16 { return 5 }\nconst X: q16 = f()\nfn main() { skip }",
        "const fn f() -> q16 { return 5 as q16 }\nconst X: q16 = f()\nfn main() { skip }",
        "const fn f(x: u32) -> q16 { return q16::from_raw(x) }\nfn main() { skip }",
        "const fn f(x: i32) -> i32 { return q16::to_raw(x) }\nfn main() { skip }",
        "const fn f(a: q16, b: q16) -> q16 { return a * b }\nfn main() { skip }",
    ]);
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn unused_generic_laws_and_targets_cannot_hide_burn() {
    reject_both(&[
        "law g<T>(v: &mut T) { burn v }\nfn main() { skip }",
        "fn bad<T>(x: &mut T) { burn x }\nlaw g<T>(v: &mut T) { cant bad(v) }\nfn main() { skip }",
        "fn bad<T>(x: &mut T) needs [Burn] fails [Horizon] { burn x }\nproof p for bad() { skip }\nfn main() { skip }",
    ]);
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn generic_arguments_follow_fixed_and_secret_inference() {
    reject_both(&[
        "a: q16\nb: q16\nfn add<T>(dst: &mut T, rhs: &T) { dst += rhs }\nfn main() { cant add::<q16>(&mut a, &b) }",
        "v: simd<secret u32, 4>\nw: simd<secret u32, 4>\nfn add<T, const N: usize>(dst: &mut simd<T, N>, src: &simd<T, N>) { dst += src }\nfn main() { cant add(&mut v, &w) }",
    ]);
}
