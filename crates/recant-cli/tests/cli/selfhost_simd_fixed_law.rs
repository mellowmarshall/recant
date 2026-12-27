use crate::selfhost::root;
use crate::selfhost_emit::{emitted, exec, native};
use crate::selfhost_impl::run_parity;
use crate::selfhost_mempark::file_runs_match;
use crate::support::{Temp, TempDir, recant};
use recant_cli::exit::Exit;

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn spec_with_trait_instances_budgets_and_executable_proofs() {
    let path = root().join("spec/lang/ed2027/simd_fixed_law.rc");
    let source = std::fs::read_to_string(path).expect("read the SIMD spec");
    run_parity(
        &source,
        12,
        &[
            (
                &[65536, 196608, 65536, 131072, 0, 1, 0, 3],
                &[10, 20, 30, 40, 1, 2, 3, 4, 7, 8, 9, 10],
            ),
            (
                &[1, u32::MAX, 3, 5, 7, 9, u32::MAX, u32::MAX, 42],
                &[0, 7, 12, u32::MAX, 2, 8, 99, 1, 0, 2, 3, 4],
            ),
        ],
    );
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn qmul_rounds_signed_halves_and_wraps_full_products() {
    let source = r#"edition "2027"
a: q16
b: q16
c: q16
x: q32
y: q32
z: q32
fn main() {
  a += qmul(b, c)
  x -= qmul(y, z)
}
"#;
    let top = 1 << 31;
    let max = u32::MAX;
    run_parity(
        source,
        0,
        &[
            (&[0, 1, 32768, 0, 0, 1, 0, top, 0], &[]),
            (&[8, max, 32768, 1, 2, max, max, top, 0], &[]),
            (&[3, max - 2, 32769, 0, 0, max - 2, max, top + 1, 0], &[]),
            (&[7, top, top, 0, 7, 0, top, 0, top], &[]),
            (&[1, top + 1, max, 8, 1, 3, top, max, top - 1], &[]),
        ],
    );
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn fixed_arrays_structs_locals_and_conversions() {
    run_parity(
        r#"edition "2027"
struct Pair { a: q16, b: q16 }
p: Pair
q: [q16; 2]
n: i32
x: q32
y: i64
fn main() {
  local value: q16 = p.b {
    p.a += -value
  } delocal value = p.b
  q[0] -= p.a
  p.b += q[1]
  n += q16::to_raw(p.a)
  p.a -= q16::from_raw(n)
  x += q32::from_raw(y)
  y += q32::to_raw(x)
}
"#,
        2,
        &[(&[123, 555, 321, 1, 2, 3, 4], &[3, 55])],
    );
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn lane_rotations_swaps_and_updates() {
    run_parity(
        r#"edition "2027"
v: simd<u32, 4>
w: simd<u32, 4>
fn main() {
  v += w
  v -= splat(2)
  v ^= w
  rotl_lanes(v, 1)
  swap_lanes(v, 1, 3)
  rotr_lanes(v, 2)
}
"#,
        8,
        &[(&[], &[10, 20, 30, 40, 2, 7, 8, 13])],
    );
    for lanes in [2, 4, 8, 16] {
        let source =
            format!("edition \"2027\"\nv: simd<i32, {lanes}>\nfn main() {{ rotl_lanes(v, 1) }}\n");
        let words = (1..=lanes as u32).collect::<Vec<_>>();
        run_parity(&source, lanes, &[(&[], &words)]);
    }
    run_parity(
        "edition \"2027\"\nv: simd<u32, 8>\nk: u32\nfn main() { rotr_lanes(v, k) }\n",
        8,
        &[(&[3], &[3, 8, 7, 10, 13, 0, 2, 22])],
    );
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn nested_secret_lanes_and_public_indices() {
    run_parity(
        r#"edition "2027"
v: [simd<secret u32, 4>; 2]
x: secret u32
i: u32
fn main() {
  v[0][i] += 1
  x ^= v[1][3]
}
"#,
        8,
        &[(&[1, 2], &[3, 4, 5, 6, 7, 8, 9, 10])],
    );
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn law_and_proof_bodies_execute_in_both_directions() {
    run_parity(
        r#"edition "2027"
x: u32
law bump(a: &mut u32) { a += 1 }
proof go for bump(a: &mut u32) { cant bump(a) }
fn main() { cant go(&mut x) }
"#,
        0,
        &[(&[12], &[]), (&[u32::MAX], &[])],
    );
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn modulo_rotations_preserve_effects_and_store_layout() {
    let source = r#"edition "2027"
v: simd<u32, 4>
k: u32
fn turn() fails [] {
  rotl_lanes(v, k)
  rotr_lanes(v, 6)
}
fn main() {
  cant turn()
  rotl_lanes(v, 8)
}
"#;
    run_parity(
        source,
        4,
        &[
            (&[4], &[1, 2, 3, 4]),
            (&[5], &[5, 6, 7, 8]),
            (&[u32::MAX], &[10, 20, 30, 40]),
        ],
    );
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn laws_can_declare_burn_and_horizon() {
    run_parity(
        r#"edition "2027"
x: u32
law erase(p: &mut u32) needs [Burn] fails [Horizon] { burn p }
law permitted() fails [Horizon] { skip }
fn main() { x += 1 }
"#,
        0,
        &[(&[42], &[])],
    );
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn vector_places_and_lane_arguments() {
    run_parity(
        r#"edition "2027"
struct Pair { a: simd<u32, 4> }
p: Pair
q: Pair
fn inc(x: &mut u32) { x += 1 }
fn main() {
  p.a += q.a
  p.a += splat(q.a[0])
  cant inc(&mut p.a[0])
}
"#,
        8,
        &[(&[], &[1, 2, 3, 4, 5, 6, 7, 8])],
    );
    run_parity(
        r#"edition "2027"
v: simd<u32, 4>
fn inc(x: &mut u32) { x += 1 }
fn main() { cant inc(&mut v[0]) }
"#,
        4,
        &[(&[], &[9, 3, 2, 1])],
    );
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn fixed_constants_and_vector_fields() {
    run_parity(
        r#"edition "2027"
const A: q16 = q16::from_int(2)
const B: q32 = q32::from_int(1)
x: q16
y: q32
fn main() {
  x += A
  y -= B
}
"#,
        0,
        &[(&[9, 13, 1], &[])],
    );
    run_parity(
        r#"edition "2027"
struct Pair { a: simd<u32, 4>, b: simd<u32, 4> }
p: Pair
v: simd<u32, 4>
k: u32
fn main() {
  p.a += p.b
  v += splat(p.b[0])
  rotl_lanes(v, 0)
  swap_lanes(v, k, 1)
}
"#,
        12,
        &[(&[3], &[1, 3, 5, 6, 7, 9, 2, 8, 3, 99, 8, 14])],
    );
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn constant_lane_index_traps_only_when_executed() {
    let source = "edition \"2027\"\nv: simd<u32, 4>\nfn main() { v[4] += 1 }\n";
    let f = Temp::with("bounds.rc", source);
    let path = f.path().to_str().expect("path");
    assert_eq!(recant(&["check", path]).code, Exit::Ok);
    let n = native(&emitted(f.path()).expect("stage 1 C"));
    for backward in [false, true] {
        let mut args = vec!["--store", "0,1,2,3,4"];
        if backward {
            args.push("--backward");
        }
        let mut cli = vec!["run", path];
        cli.extend_from_slice(&args);
        let r = recant(&cli);
        assert_eq!(r.code, Exit::Stop);
        assert_eq!(r.out.trim_end(), "stop SAssert");
        assert_eq!(
            exec(n.bin.path(), &args),
            (Some(3), r.out.trim_end().to_owned())
        );
    }
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn compound_fixed_constants_and_rounding() {
    run_parity(
        r#"edition "2027"
const A: q16 = q16::from_int(1) + q16::from_int(2)
const B: q32 = q32::from_int(-2147483648)
const C: q16 = qmul(A, q16::from_raw(-32768))
const D: q32 = qmul(q32::from_raw(-3), q32::from_raw(2147483648))
const E: q16 = q32::from_raw(-32768) as q16
const F: q32 = q16::from_raw(-1) as q32
const V: [q16; 2] = [0, q16::ONE]
const assert q16::to_raw(A) == 196608
const assert q16::FRAC_BITS == 16
const assert q32::FRAC_BITS == 32
const assert q16::to_raw(q16::ONE) == 65536
const assert q32::to_raw(q32::ONE) == 4294967296
x: q16
y: q32
fn main() {
  x += A
  x -= C
  x ^= E
  x += V[1]
  y += B
  y ^= D
  y -= F
}
"#,
        0,
        &[(&[9, 13, 1], &[])],
    );
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn signed_narrow_inputs_wrap_before_conversion() {
    run_parity(
        r#"edition "2027"
a: q16
b: q32
x: i8
y: i16
fn main() {
  a += q16::from_int(x + x)
  b += q32::from_int(y + y)
  a -= q16::from_int(-32768)
  b -= q32::from_int(-2147483648)
  a ^= q16::from_raw(-2147483648)
  b ^= q32::from_raw(2147483648)
}
"#,
        0,
        &[(&[0, 0, 0, 127, 32767], &[]), (&[1, 2, 3, 64, 16384], &[])],
    );
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn fixed_casts_and_limits() {
    run_parity(
        r#"edition "2027"
const L: q16 = q16::MIN
const H: q32 = q32::MAX
a: q16
b: q32
x: i32
y: i64
n: u32
fn main() {
  x += a as i32
  y += b as i64
  a += x as q16
  b += y as q32
  a += b as q16
  b += a as q32
  a -= L
  b ^= H
  n += q16::BITS + q32::BYTES + q16::FRAC_BITS
}
"#,
        0,
        &[
            (&[1, 32768, 0, 0, 0, 0, 0], &[]),
            (&[u32::MAX, 1, u32::MAX, 1, 7, 8, 1], &[]),
        ],
    );
}

include!("selfhost_simd_fixed_law_generics.rs");

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn generic_rotl_lanes_shares_indexed_reads_per_instance() {
    run_parity(
        r#"edition "2027"
a: simd<u32, 4>
b: simd<u32, 8>
amounts: simd<u32, 4>
fn rot<const N: usize>(v: &mut simd<u32, N>, w: &simd<u32, 4>) {
  rotl_lanes(v, w[0])
}
fn main() {
  cant rot::<4>(&mut a, &amounts)
  cant rot::<8>(&mut b, &amounts)
}
"#,
        16,
        &[
            (&[], &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 7, 0, 0, 0]),
            (&[], &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 4, 0, 0, 0]),
        ],
    );
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn generic_rotl_lanes_rejects_signed_amount_in_second_instance() {
    let source = r#"edition "2027"
a: simd<u32, 4>
b: simd<u32, 8>
u: u32
s: i32
fn rot<T, const N: usize>(v: &mut simd<u32, N>, k: T) {
  rotl_lanes(v, k)
}
fn main() {
  cant rot::<u32, 4>(&mut a, u)
  cant rot::<i32, 8>(&mut b, s)
}
"#;
    crate::selfhost_cgen::accept_all(&[source.replace("i32", "u32")]);
    let f = Temp::with("signed_rotation.rc", source);
    let checked = recant(&["check".as_ref(), f.path().as_os_str()]);
    assert_eq!(checked.code, Exit::Diagnostics);
    assert!(emitted(f.path()).is_none(), "Stage 1 accepted {source}");
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn vector_tuple_fields_and_indexed_rotations() {
    run_parity(
        r#"edition "2027"
pair: (simd<u32, 4>, u32)
fn main() {
  pair.0 += splat(3)
  rotl_lanes(pair.0, 1)
}
"#,
        4,
        &[(&[7], &[2, 5, 9, 1])],
    );
    run_parity(
        r#"edition "2027"
v: simd<u32, 4>
w: simd<u32, 4>
fn main() { rotl_lanes(v, w[0]) }
"#,
        8,
        &[(&[], &[1, 2, 3, 4, 7, 3, 4, 5])],
    );
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn constant_function_keeps_fixed_scale() {
    run_parity(
        r#"edition "2027"
const fn scale(a: q16, b: q16) -> q16 { return qmul(a, b) }
const C: q16 = scale(q16::from_int(3), q16::from_raw(-32768))
x: q16
fn main() { x += C }
"#,
        0,
        &[(&[89], &[])],
    );
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn swap_vectors_and_distinct_lanes() {
    run_parity(
        r#"edition "2027"
v: simd<u32, 4>
w: simd<u32, 4>
fn main() {
  swap(v, w)
  swap(v[0], v[1])
}
"#,
        8,
        &[(&[], &[1, 2, 3, 4, 5, 6, 7, 8])],
    );
}
