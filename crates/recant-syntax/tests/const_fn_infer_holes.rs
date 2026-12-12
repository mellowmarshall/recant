#![doc = "Selective const generic dimension inference with bare unbound underscore holes."]
use recant_syntax::parse_checked;
use std::path::Path;

fn check(decls: &str) {
    let source = format!("edition \"2027\"\n{decls}\nout: i32\nfn main() {{}}\n");
    parse_checked(&source).unwrap_or_else(|e| panic!("{source}\n{e:?}"));
}

fn check_program(source: &str) {
    parse_checked(source).unwrap_or_else(|e| panic!("{source}\n{e:?}"));
}

fn check_with_lib(lib: &str, source: &str) {
    let read = |path: &Path| -> std::io::Result<String> {
        if path.file_name().is_some_and(|n| n == "lib.rc") {
            Ok(lib.into())
        } else {
            Err(std::io::ErrorKind::NotFound.into())
        }
    };
    recant_syntax::contracts::parse_file_with(Path::new("main.rc"), source, &read)
        .unwrap_or_else(|e| panic!("{source}\n{e:?}"));
}

#[test]
fn polyphase_computed_nested_mixed_and_impl_holes() {
    check_program(
        r#"edition "2027"
struct Point { x: u32, y: u32 }
struct Filter { bias: i32 }
type Pair = ([i32; 3], u32)
const fn phase<const N: u32, const P: u32, const S: u32>(bank: [i32; N]) -> [i32; (N - P + S - 1) / S] {
  [bank[i] for i in (P..N).step_by(S)]
}
const fn mix<const P: u32, const N: u32, const S: u32, const M: u32>(a: [i32; N], b: [u32; M]) -> u32 {
  (a[P] as u32) + b[M - 1] + N + S + M
}
const fn matrix<const R: u32, const C: u32>(g: [[u32; C]; R]) -> u32 { g[R - 1][C - 1] + R * 10 + C }
const fn cube<const A: u32, const B: u32, const C: u32>(g: [[[u32; C]; B]; A]) -> u32 { g[0][0][0] + A * 100 + B * 10 + C }
const fn dot<const N: u32>(a: [u32; N], b: [u32; N]) -> u32 { let mut s: u32 = 0; for i in 0..N { s += a[i] * b[i] }; s }
const fn pair_head<const N: u32, const K: u32>(p: ([i32; N], u32)) -> u32 { (p.0[0] as u32) + p.1 + N + K }
const fn point_sum<const N: u32, const K: u32>(a: [Point; N]) -> u32 { a[0].x + a[N - 1].y + N + K }
const fn mix_bytes<const A: u32, const B: u32>(raw: [u8; A], vals: [u32; B]) -> u32 { (raw[A - 1] as u32) + vals[B - 1] + A + B }
const fn rec<const N: u32, const K: u32>(a: [u32; N], x: u32) -> u32 { if x == 0 { return a[0] + K }; rec::<_, K>(a, x - 1) + 1 }
const fn make_filter() -> Filter { Filter { bias: 11 } }
const H: [i32; 16] = [-300, -200, 0, 500, 1300, 2300, 3200, 3700, 3700, 3200, 2300, 1300, 500, 0, -200, -300]
const A: [i32; 6] = phase::<_, 0, 3>(H)
const B: [i32; 5] = phase::<_, 1, 3>(H)
const C: [i32; 5] = phase::<_, 2, 3>(H)
const assert A == [-300, 500, 3200, 3200, 500, -300]
const assert B == [-200, 1300, 3700, 2300, 0]
const assert C == [0, 2300, 3700, 1300, -200]
const assert phase::<len(H), 0, 3>(H) == A
const assert phase::<_, 0, 3>(H.reverse()) == [-300, 500, 3200, 3200, 500, -300]
const assert phase::<_, 0, 3>([H[i] * 2 for i in 0..16]) == [-600, 1000, 6400, 6400, 1000, -600]
const assert phase::<_, 0, 3>(phase::<_, 0, 2>(H)) == [-300, 3200, 500]
const assert mix::<1, _, 3, _>(H, [10, 20, 30]) == ((-200 as u32) + 30 + 16 + 3 + 3)
const assert mix::<0, 16, 3, _>(H, [4, 5]) == ((-300 as u32) + 5 + 16 + 3 + 2)
const assert matrix::<_, 3>([[1, 2, 3], [4, 5, 6]]) == 29
const assert matrix::<2, _>([[1, 2, 3], [4, 5, 6]]) == 29
const assert matrix::<_, _>([[1, 2, 3], [4, 5, 6]]) == 29
const assert cube::<_, 2, _>([[[7, 8, 9], [1, 2, 3]]]) == 130
const assert cube::<1, _, 3>([[[7, 8, 9], [1, 2, 3]]]) == 130
const assert dot::<_>([2, 3, 4], [2, 3, 4]) == 29
const P: Pair = ([5, 6, 7], 9)
const assert pair_head::<_, 4>(P) == 21
const assert point_sum::<_, 6>([Point { x: 2, y: 8 }; 3]) == 19
const assert mix_bytes::<3, _>(b"abc", [10, 20]) == 124
const assert rec::<_, 2>([40, 1], 3) == 45
const F: Filter = Filter { bias: 5 }
const assert Filter::pick::<_, 3>(H) == 500
const assert F.biased::<_, 3>(H) == 505
const assert make_filter().biased::<_, 3>(H) == 511
out: i32
impl Filter {
  const fn pick<const N: u32, const P: u32>(bank: [i32; N]) -> i32 { bank[P] }
  const fn biased<const N: u32, const P: u32>(self, bank: [i32; N]) -> i32 { bank[P] + self.bias }
}
fn main() {}
"#,
    );
}

#[test]
fn deferred_generic_forwarding_and_const_fn_discard_wildcards() {
    check(
        r#"
const fn phase<const N: u32, const P: u32, const S: u32>(bank: [i32; N]) -> [i32; (N - P + S - 1) / S] {
  [bank[i] for i in (P..N).step_by(S)]
}
const fn two_stage<const N: u32, const P: u32, const S: u32>(bank: [i32; N]) -> [i32; (((N - P + S - 1) / S) - 0 + 2 - 1) / 2] {
  let first = phase::<_, P, S>(bank)
  phase::<_, 0, 2>(first)
}
const fn two_stage_deferred<const N: u32, const P: u32, const S: u32>(bank: [i32; N]) -> [i32; ((N - P + S - 1) / S + 1) / 2] {
  let first = [bank[i] for i in (P..N).step_by(S)]
  phase::<_, 0, 2>(first)
}
const fn with_discards(_: u32, bank: [i32; 16]) -> [i32; 6] {
  let _ = 15
  let mut acc: i32 = 0
  for _ in 0..1 {
    acc += phase::<_, 0, 3>(bank)[0]
  }
  let _ = acc
  phase::<_, 0, 3>(bank)
}
const fn inner_hole<const N: u32>(a: [i32; N]) -> [i32; (N - 0 + 3 - 1) / 3] {
  phase::<_, 0, 3>(a)
}
const fn outer_generic_underscore<const _: u32>(a: [i32; _]) -> [i32; (_ - 0 + 3 - 1) / 3] {
  inner_hole::<_>(a)
}
const fn non_generic_helper(a: [i32; 16]) -> [i32; 6] {
  phase::<_, 0, 3>(a)
}
const fn outer_isolated<const _: u32>(a: [i32; 16]) -> [i32; 6] {
  non_generic_helper(a)
}
const H: [i32; 16] = [-300, -200, 0, 500, 1300, 2300, 3200, 3700, 3700, 3200, 2300, 1300, 500, 0, -200, -300]
const fn range_len_probe() -> [u32; 6] {
  [i for i in 0..len(phase::<_, 0, 3>(H))]
}
const assert two_stage::<16, 0, 3>(H) == [-300, 3200, 500]
const assert two_stage_deferred::<16, 0, 3>(H) == [-300, 3200, 500]
const assert with_discards(99, H) == [-300, 500, 3200, 3200, 500, -300]
const assert outer_generic_underscore::<16>(H) == [-300, 500, 3200, 3200, 500, -300]
const assert outer_isolated::<15>(H) == [-300, 500, 3200, 3200, 500, -300]
const assert range_len_probe() == [0, 1, 2, 3, 4, 5]
"#,
    );
}

#[test]
fn procedure_expressions_contracts_and_bound_const_underscore() {
    check_program(
        r#"edition "2027"
const fn phase<const N: u32, const P: u32, const S: u32>(bank: [i32; N]) -> [i32; (N - P + S - 1) / S] {
  [bank[i] for i in (P..N).step_by(S)]
}
const H: [i32; 16] = [-300, -200, 0, 500, 1300, 2300, 3200, 3700, 3700, 3200, 2300, 1300, 500, 0, -200, -300]
arr: [i32; len(phase::<_, 0, 3>(H))]
out: i32
fn run<const K: u32>(y: &mut i32)
  requires y == 0
  ensures y == phase::<_, 0, 3>(H)[1]
{
  y += phase::<_, 0, 3>(H)[1]
  y += (K as i32)
  y -= (K as i32)
}
fn main() {
  cant run::<7>(&mut out)
  for i in 0..len(phase::<_, 0, 3>(H)) {
    arr[i] += phase::<_, 0, 3>(H)[0]
  }
}
"#,
    );

    check_program(
        r#"edition "2027"
const _: u32 = 16
const fn phase<const N: u32, const P: u32, const S: u32>(bank: [i32; N]) -> [i32; (N - P + S - 1) / S] {
  [bank[i] for i in (P..N).step_by(S)]
}
const H: [i32; 16] = [-300, -200, 0, 500, 1300, 2300, 3200, 3700, 3700, 3200, 2300, 1300, 500, 0, -200, -300]
const A: [i32; 6] = phase::<_, 0, 3>(H)
const B: [i32; 6] = phase::<(_), 0, 3>(H)
const C: [i32; 6] = phase::<_ + 0, 0, 3>(H)
const assert A == B && B == C
out: i32
fn main() {
  out += A[0]
}
"#,
    );
}

#[test]
fn imported_const_fn_holes_and_lexical_binding_isolation() {
    let lib = r#"edition "2027"
const fn phase<const N: u32, const P: u32, const S: u32>(bank: [i32; N]) -> [i32; (N - P + S - 1) / S] {
  [bank[i] for i in (P..N).step_by(S)]
}
const fn split0<const N: u32>(bank: [i32; N]) -> [i32; (N - 0 + 3 - 1) / 3] {
  phase::<_, 0, 3>(bank)
}
"#;
    check_with_lib(
        lib,
        r#"edition "2027"
import "lib.rc" as lib
const H: [i32; 16] = [-300, -200, 0, 500, 1300, 2300, 3200, 3700, 3700, 3200, 2300, 1300, 500, 0, -200, -300]
const A: [i32; 6] = lib::phase::<_, 0, 3>(H)
const assert A == [-300, 500, 3200, 3200, 500, -300]
out: i32
fn main() { out += A[0] }
"#,
    );

    check_with_lib(
        lib,
        r#"edition "2027"
import "lib.rc" as lib
const _: u32 = 15
const H: [i32; 16] = [-300, -200, 0, 500, 1300, 2300, 3200, 3700, 3700, 3200, 2300, 1300, 500, 0, -200, -300]
const A: [i32; 6] = lib::split0(H)
const assert A == [-300, 500, 3200, 3200, 500, -300]
out: i32
fn main() { out += A[0] }
"#,
    );

    let lib_with_bound = r#"edition "2027"
const _: u32 = 15
const fn phase<const N: u32, const P: u32, const S: u32>(bank: [i32; N]) -> [i32; (N - P + S - 1) / S] {
  [bank[i] for i in (P..N).step_by(S)]
}
"#;
    check_with_lib(
        lib_with_bound,
        r#"edition "2027"
import "lib.rc" as lib
const H: [i32; 16] = [-300, -200, 0, 500, 1300, 2300, 3200, 3700, 3700, 3200, 2300, 1300, 500, 0, -200, -300]
const A: [i32; 6] = lib::phase::<_, 0, 3>(H)
const assert A == [-300, 500, 3200, 3200, 500, -300]
out: i32
fn main() { out += A[0] }
"#,
    );

    let lib_with_16 = r#"edition "2027"
const _: u32 = 16
const fn phase<const N: u32, const P: u32, const S: u32>(bank: [i32; N]) -> [i32; (N - P + S - 1) / S] {
  [bank[i] for i in (P..N).step_by(S)]
}
"#;
    check_with_lib(
        lib_with_16,
        r#"edition "2027"
import "lib.rc"
const H: [i32; 16] = [-300, -200, 0, 500, 1300, 2300, 3200, 3700, 3700, 3200, 2300, 1300, 500, 0, -200, -300]
const A: [i32; 6] = phase::<_, 0, 3>(H)
const assert A == [-300, 500, 3200, 3200, 500, -300]
out: i32
fn main() { out += A[0] }
"#,
    );
}

#[test]
fn computed_argument_evaluates_once_and_preserves_order_and_limits() {
    check(
        r#"
const fn expensive() -> [i32; 4] {
  let mut k: u32 = 0
  while k < 25000 {
    k += 1
  }
  [1, 2, 3, (k as i32)]
}
const fn take_one<const N: u32, const P: u32>(a: [i32; N]) -> i32 { a[P] }
const assert take_one::<_, 3>(expensive()) == 25000
"#,
    );

    let order = r#"edition "2027"
const fn div0() -> u32 { 1 / 0 }
const fn oob() -> [i32; 2] { let a: [i32; 2] = [1, 2]; [a[5], 0] }
const fn pick<const N: u32, const P: u32>(a: [i32; N]) -> i32 { a[P] }
const X = pick::<_, div0()>(oob())
fn main() {}
"#;
    let errors = parse_checked(order).expect_err(order);
    assert!(
        errors.iter().any(|e| e.message.contains("zero")),
        "{errors:?}"
    );

    let depth = r#"edition "2027"
const fn inf<const N: u32, const K: u32>(a: [u32; N]) -> u32 { inf::<_, K>(a) }
const X = inf::<_, 1>([1, 2])
fn main() {}
"#;
    let errors = parse_checked(depth).expect_err(depth);
    assert!(
        errors
            .iter()
            .any(|e| e.message.contains("MAX_CONST_CALL_DEPTH")),
        "{errors:?}"
    );
}

#[test]
fn call_sites_evaluates_inferred_hole_calls_for_hover() {
    let source = r#"edition "2027"
const fn phase<const N: u32, const P: u32, const S: u32>(bank: [i32; N]) -> [i32; (N - P + S - 1) / S] {
  [bank[i] for i in (P..N).step_by(S)]
}
const H: [i32; 16] = [-300, -200, 0, 500, 1300, 2300, 3200, 3700, 3700, 3200, 2300, 1300, 500, 0, -200, -300]
const A: [i32; 6] = phase::<_, 0, 3>(H)
out: i32
fn main() { out += A[0] }
"#;
    let read = |_: &Path| -> std::io::Result<String> { Err(std::io::ErrorKind::NotFound.into()) };
    let sites = recant_syntax::const_values::call_sites(None, source, &read)
        .unwrap_or_else(|e| panic!("{e:?}"));
    assert!(
        sites
            .values()
            .any(|v| v == "[-300, 500, 3200, 3200, 500, -300]"),
        "{sites:?}"
    );
}
