#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn vector_instances_have_separate_temporaries() {
    run_parity(
        r#"edition "2027"
a: simd<u16, 4>
b: simd<u16, 4>
c: simd<u32, 8>
d: simd<u32, 8>
fn add_simd<T, const N: usize>(dst: &mut simd<T, N>, rhs: &simd<T, N>) {
  dst += rhs
}
fn main() {
  cant add_simd::<u16, 4>(&mut a, &b)
  cant add_simd::<u32, 8>(&mut c, &d)
}
"#,
        24,
        &[(
            &[],
            &[
                65535, 2, 3, 4, 2, 3, 4, 5, 65536, 8, 1, 2, 3, 4, 5, 6, 1, 8, 7, 6, 5, 4, 3, 2,
            ],
        )],
    );
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn scalar_instances_preserve_fixed_types() {
    run_parity(
        r#"edition "2027"
a: q16
b: q16
c: i32
d: i32
e: q32
f: q32
fn add_any<T>(dst: &mut T, rhs: &T) { dst += rhs }
fn main() {
  cant add_any(&mut a, &b)
  cant add_any(&mut c, &d)
  cant add_any(&mut e, &f)
}
"#,
        0,
        &[(&[1, 2, 3, 4, 5, 6, 7, 8], &[])],
    );
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn aliases_and_const_only_vectors() {
    run_parity(
        r#"edition "2027"
type Vec4 = simd<u32, 4>
type F16 = q16
v: Vec4
x: F16
fn turn<const N: usize>(a: &mut simd<u32, N>) { rotl_lanes(a, 1) }
fn main() {
  x += q16::from_int(1)
  v += splat(3)
  cant turn::<4>(&mut v)
}
"#,
        4,
        &[(&[9], &[1, 2, 3, 4])],
    );
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn generic_law_and_proof_target() {
    run_parity(
        r#"edition "2027"
x: u32
y: u16
fn inc<T>(v: &mut T) { v += 1 }
law id_gen<T>(v: &mut T) {
  cant inc(v)
  recant inc(v)
}
proof inv for inc(v: &mut u32) { cant inc(v) }
fn main() {
  cant id_gen(&mut x)
  cant id_gen(&mut y)
  cant inv(&mut x)
}
"#,
        0,
        &[(&[1, 2], &[])],
    );
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn imported_law_and_qualified_proof_target() {
    let dir = TempDir::new("law");
    dir.write(
        "step.rc",
        r#"edition "2027"
pub fn step(x: &mut q16) { x += qmul(q16::ONE, q16::from_int(2)) }
pub law advance(x: &mut q16) { cant step(x) }
pub proof inv for step(x: &mut q16) { recant step(x) }
"#,
    );
    let source = r#"edition "2027"
import "step.rc" as lib
x: q16
proof check_step for lib::step(v: &mut q16) { cant lib::step(v) }
fn main() {
  cant lib::advance(&mut x)
  cant lib::inv(&mut x)
  cant check_step(&mut x)
}
"#;
    let f = dir.write("main.rc", source);
    assert!(file_runs_match(&f, source) >= 16);
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn public_and_secret_instances_do_not_share_reads() {
    run_parity(
        r#"edition "2027"
a: simd<u32, 4>
b: simd<u32, 4>
c: simd<secret u32, 4>
d: simd<secret u32, 4>
fn add<T, const N: usize>(dst: &mut simd<T, N>, src: &simd<T, N>) { dst += src }
fn main() {
  cant add::<u32, 4>(&mut a, &b)
  cant add::<secret u32, 4>(&mut c, &d)
}
"#,
        16,
        &[(&[], &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15])],
    );
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn const_generic_vector_structs() {
    run_parity(
        r#"edition "2027"
struct SimdBox<const N: usize> { lanes: simd<u32, N> }
x: SimdBox<4>
fn main() { x.lanes += splat(5) }
"#,
        4,
        &[(&[], &[9, 17, 3, 6])],
    );
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn unused_generic_laws_and_targets_keep_their_effects() {
    run_parity(
        r#"edition "2027"
x: u32
fn inc<T>(v: &mut T) { v += 1 }
law id<T>(v: &mut T) { cant inc(v)
  recant inc(v) }
proof inverse for inc() { skip }
fn main() { x ^= 1 }
"#,
        0,
        &[(&[3], &[])],
    );
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn vector_array_fields_keep_both_dimensions() {
    run_parity(
        r#"edition "2027"
struct Wrap<T> { a: [T; 2] }
w: Wrap<simd<u32, 4>>
o: u32
fn main() {
  w.a[1][2] += 3
  o += w.a[1][2]
}
"#,
        8,
        &[(&[5], &[1, 2, 3, 4, 5, 6, 7, 8])],
    );
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn fixed_trait_methods_keep_local_types() {
    run_parity(
        r#"edition "2027"
trait Gain { fn apply(&mut self, gain: &Self); }
x: q16
g: q16
impl Gain for q16 {
  fn apply(&mut self, gain: &Self) {
    local tmp: q16 = qmul(self, gain) { skip } delocal tmp = qmul(self, gain)
  }
}
fn add<T>(dst: &mut T, src: &T) { dst += src }
fn main() {
  cant add(&mut x, &g)
  cant x.apply(&g)
}
"#,
        0,
        &[(&[98304, 32768], &[])],
    );
}
