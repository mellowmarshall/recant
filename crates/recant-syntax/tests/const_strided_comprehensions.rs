#![doc = "Const-generic strided array and range comprehensions."]
use recant_syntax::parse_checked;

fn accept(decls: &str) {
    let source = format!("edition \"2027\"\n{decls}\nout: u32\nfn main() {{}}\n");
    parse_checked(&source).unwrap_or_else(|e| panic!("{source}\n{e:?}"));
}

#[test]
fn generic_array_and_range_strided_comprehensions() {
    accept(
        r#"
struct Point { x: u32, y: u32 }
const K: u32 = 3
const fn step_val() -> u32 { 2 }
const fn dec_arr<const N: u32, const M: u32>(a: [u32; N]) -> [u32; M] {
  [x for x in a.step_by(2)]
}
const fn dec_formula<const N: u32>(a: [u32; N]) -> [u32; (N + 1) / 2] {
  [x for x in a.step_by(step_val())]
}
const fn dec_step_rev<const N: u32, const S: u32>(a: [u32; N]) -> [u32; (N - 1) / S + 1] {
  [x for x in a.step_by(S).rev()]
}
const fn dec_rev_step<const N: u32, const S: u32>(a: [u32; N]) -> [u32; (N - 1) / S + 1] {
  [x for x in a.rev().step_by(S)]
}
const fn dec_const_k<const N: u32, const M: u32>(a: [u32; N]) -> [u32; M] {
  [x for x in a.step_by(K)]
}
const fn dec_fixed<const N: u32>(a: [u32; N]) -> [u32; 3] {
  [x for x in a.step_by(2)]
}
const fn dec_range<const N: u32, const S: u32>(bias: u32) -> [u32; (N - 1) / S + 1] {
  [i + bias for i in (0..N).step_by(S)]
}
const fn dec_range_sr<const N: u32, const S: u32>() -> [u32; (N - 1) / S + 1] {
  [i for i in (0..N).step_by(S).rev()]
}
const fn dec_range_rs<const N: u32, const S: u32>() -> [u32; (N - 1) / S + 1] {
  [i for i in (0..N).rev().step_by(S)]
}
const fn dec_range_typed<const N: u32>() -> [u32; (N + 1) / 2] {
  [i for i in (0 as u32..N).step_by(2)]
}
const fn dec_points<const N: u32, const M: u32>(ps: [Point; N]) -> [u32; M] {
  [x * 10 + y for Point { x, y } in ps.rev().step_by(2)]
}
const fn dec_pairs<const N: u32, const M: u32>(ps: [(u32, u32); N]) -> [u32; M] {
  [a + b for (a, b) in ps.step_by(2).rev()]
}
const fn dec_step1_same<const N: u32>(a: [u32; N]) -> [u32; N] {
  [x for x in a.step_by(1)]
}
const fn dec_step1_rev<const N: u32>(a: [u32; N]) -> [u32; N] {
  [x for x in a.rev().step_by(1)]
}
const fn dec_step1_m<const N: u32, const M: u32>(a: [u32; N]) -> [u32; M] {
  [x for x in a.step_by(1)]
}
const fn dec_range_step1<const N: u32>() -> [u32; N] {
  [i for i in (0..N).step_by(1)]
}
const fn dec_huge_step<const N: u32>(a: [u32; N]) -> [u32; 1] {
  [x for x in a.step_by(u64::MAX)]
}
const fn dec_huge_rev<const N: u32>(a: [u32; N]) -> [u32; 1] {
  [x for x in a.rev().step_by(u64::MAX)]
}
const fn range_huge_step<const N: u32>() -> [u32; 1] {
  [i for i in (0..N).rev().step_by(u32::MAX)]
}
const A6: [u32; 6] = [10, 20, 30, 40, 50, 60]
const A5: [u32; 5] = [10, 20, 30, 40, 50]
const A7: [u32; 7] = [0, 1, 2, 3, 4, 5, 6]
const A8: [u32; 8] = [0, 1, 2, 3, 4, 5, 6, 7]
const A1: [u32; 1] = [99]
const PTS: [Point; 4] = [
  Point { x: 1, y: 2 },
  Point { x: 3, y: 4 },
  Point { x: 5, y: 6 },
  Point { x: 7, y: 8 },
]
const PAIRS: [(u32, u32); 5] = [(1, 1), (2, 2), (3, 3), (4, 4), (5, 5)]
const assert dec_arr::<6, 3>(A6) == [10, 30, 50]
const assert dec_arr::<5, 3>(A5) == [10, 30, 50]
const assert dec_formula(A5) == [10, 30, 50]
const assert dec_formula(A6) == [10, 30, 50]
const assert dec_formula(A1) == [99]
const assert dec_step_rev::<6, 2>(A6) == [50, 30, 10]
const assert dec_rev_step::<6, 2>(A6) == [60, 40, 20]
const assert dec_step_rev::<5, 2>(A5) == [50, 30, 10]
const assert dec_rev_step::<5, 2>(A5) == [50, 30, 10]
const assert dec_step_rev::<8, 3>(A8) == [6, 3, 0]
const assert dec_rev_step::<8, 3>(A8) == [7, 4, 1]
const assert dec_step_rev::<5, 10>(A5) == [10]
const assert dec_rev_step::<5, 10>(A5) == [50]
const assert dec_step_rev::<1, 10>(A1) == [99]
const assert dec_rev_step::<1, 10>(A1) == [99]
const assert dec_const_k::<7, 3>(A7) == [0, 3, 6]
const assert dec_fixed(A5) == [10, 30, 50]
const assert dec_fixed(A6) == [10, 30, 50]
const assert dec_range::<8, 3>(10) == [10, 13, 16]
const assert dec_range_sr::<8, 3>() == [6, 3, 0]
const assert dec_range_rs::<8, 3>() == [7, 4, 1]
const assert dec_range_sr::<7, 3>() == [6, 3, 0]
const assert dec_range_rs::<7, 3>() == [6, 3, 0]
const assert dec_range_sr::<5, 9>() == [0]
const assert dec_range_rs::<5, 9>() == [4]
const assert dec_range_typed::<5>() == [0, 2, 4]
const assert dec_points::<4, 2>(PTS) == [78, 34]
const assert dec_pairs::<5, 3>(PAIRS) == [10, 6, 2]
const assert dec_step1_same(A5) == A5
const assert dec_step1_rev(A5) == [50, 40, 30, 20, 10]
const assert dec_step1_m::<5, 5>(A5) == A5
const assert dec_step_rev::<5, 1>(A5) == [50, 40, 30, 20, 10]
const assert dec_range_step1::<4>() == [0, 1, 2, 3]
const assert dec_huge_step(A5) == [10]
const assert dec_huge_rev(A5) == [50]
const assert range_huge_step::<4294967295>() == [4294967294]
"#,
    );
}

#[test]
fn nested_arrays_combinators_and_generic_impls() {
    let source = r#"edition "2027"
struct Buf<const N: u32> { data: [u32; N] }
enum Op { Skip, Add(u32), Scale { by: u32 } }
const fn sum_any<const K: u32>(xs: [u32; K]) -> u32 { xs.sum() }
const fn id_any<const K: u32>(xs: [u32; K]) -> [u32; K] { xs }
const fn twice(s: u32) -> u32 { s * 2 }
const fn sum_dec<const N: u32>(a: [u32; N]) -> u32 {
  let b = [x for x in a.step_by(2)]
  sum_any(b) + b.first() + b.last() + b.len()
}
const fn chain_dec<const N: u32, const M: u32>(a: [u32; N]) -> [u32; M] {
  let first = id_any([x + 1 for x in a.step_by(2)])
  let mut second = [y * 2 for y in first.rev().step_by(2)]
  second[0] += 1
  second
}
const fn dec_2d<const R: u32, const C: u32, const SR: u32, const SC: u32>(
  g: [[u32; C]; R],
) -> [[u32; (C - 1) / SC + 1]; (R - 1) / SR + 1] {
  [[x for x in row.step_by(SC).rev()] for row in g.rev().step_by(SR)]
}
const fn dec_inner_fixed_outer<const C: u32>(g: [[u32; C]; 2]) -> [[u32; (C + 1) / 2]; 2] {
  [[x for x in row.step_by(2)] for row in g]
}
const fn dec_outer_fixed_inner<const R: u32>(g: [[u32; 3]; R]) -> [[u32; 3]; (R + 1) / 2] {
  [row for row in g.step_by(2)]
}
const fn dec_3d<const D: u32>() -> [[[u32; (D + 1) / 2]; (D + 1) / 2]; (D + 1) / 2] {
  [[[i + j + k for k in (0..D).step_by(2)] for j in (0..D).step_by(2)] for i in (0..D).step_by(2)]
}
const fn dec_branch<const N: u32, const M: u32>(a: [u32; N], flip: bool) -> [u32; M] {
  if flip { [x for x in a.rev().step_by(2)] } else { [x for x in a.step_by(2)] }
}
const fn dec_branch_fixed<const N: u32>(a: [u32; N], zero: bool) -> [u32; 2] {
  if zero { [0, 0] } else { [x for x in a.step_by(2)] }
}
const fn dec_with_len<const N: u32, const M: u32>(a: [u32; N]) -> ([u32; M], u32) {
  let out = [x for x in a.step_by(2)]
  (out, out.len())
}
const fn dec_zip_enum<const N: u32>(a: [u32; N]) -> u32 {
  let b = [x for x in a.step_by(2)]
  let c = [x for x in a.rev().step_by(2)]
  let mut acc: u32 = 0
  for (i, (x, y)) in b.zip(c).enumerate() {
    acc += i * (x + y)
  }
  acc
}
const fn dec_combinators<const N: u32>(bank: [i32; N]) -> i32 {
  let s = [u for u in bank.step_by(2)]
  let rep = [v for v in s.repeat::<2>()]
  let cat = [v for v in s.concat([10, 20])]
  let cat_r = [v for v in [10, 20].concat(s)]
  let sk = [v for v in s.skip::<1>()]
  let ch = [w[0] + w[1] for w in s.repeat::<2>().chunks::<2>()]
  let wi = [w[0] + w[1] for w in s.windows::<2>()]
  let zp = [a + (b as i32) for (a, b) in s.zip([1, 2, 3])]
  let zr = [(a as i32) + b for (a, b) in [1, 2, 3].zip(s)]
  let (h, t) = s.split_first()
  let (p, l) = s.split_last()
  let (left, right) = s.split_at::<2>()
  rep[0] + cat[0] + cat_r[0] + sk[0] + ch[0] + wi[0] + zp[0] + zr[0] + h + t[0] + p[0] + l + left[1] + right[0]
}
const fn dec_flatten<const R: u32, const C: u32, const M: u32>(g: [[i32; C]; R]) -> [i32; M] {
  [[u for u in row.step_by(2)] for row in g.step_by(2)].flatten()
}
const fn dec_transpose<const R: u32, const C: u32>(
  g: [[u32; C]; R],
) -> [[u32; (R + 1) / 2]; (C + 1) / 2] {
  [[x for x in row.step_by(2)] for row in g.step_by(2)].transpose()
}
const fn dec_bytes<const N: u32>(bs: [u8; N]) -> u32 {
  u32::from_le_bytes([b for b in bs.step_by(2)])
}
const fn dec_fixed_input_sym_stride<const S: u32, const M: u32>(a: [u32; 7]) -> [u32; M] {
  [x for x in a.step_by(S)]
}
const fn dec_enums<const N: u32, const M: u32>(ops: [Op; N]) -> [u32; M] {
  [match op { Op::Skip => 0, Op::Add(v) => v, Op::Scale { by } => by * 10 } for op in ops.step_by(2)]
}
const fn dec_twice<const N: u32, const S: u32, const M: u32>(a: [u32; N]) -> [u32; M] {
  [x for x in a.step_by(twice(S))]
}
const fn dec_first_two<const N: u32>(a: [u32; N]) -> u32 {
  let [x, y] = [v for v in a.step_by(2)]
  x * 10 + y
}
const fn dec_singleton<const N: u32>(a: [u32; N]) -> [u32; N] {
  [x for x in a.step_by(2)]
}
const G35: [[u32; 5]; 3] = [[1, 2, 3, 4, 5], [6, 7, 8, 9, 10], [11, 12, 13, 14, 15]]
const OPS: [Op; 5] = [Op::Add(2), Op::Skip, Op::Scale { by: 3 }, Op::Add(4), Op::Add(5)]
const B5: Buf<5> = Buf::<5>::make([2, 4, 6, 8, 10])
const assert sum_dec([10, 20, 30, 40, 50]) == 153
const assert chain_dec::<7, 2>([1, 2, 3, 4, 5, 6, 7]) == [17, 8]
const assert dec_2d::<3, 5, 2, 2>(G35) == [[15, 13, 11], [5, 3, 1]]
const assert dec_inner_fixed_outer([[1, 2, 3, 4, 5], [6, 7, 8, 9, 10]]) == [[1, 3, 5], [6, 8, 10]]
const assert dec_outer_fixed_inner([[1, 2, 3], [4, 5, 6], [7, 8, 9]]) == [[1, 2, 3], [7, 8, 9]]
const assert dec_3d::<3>()[1][1][1] == 6
const assert dec_branch::<6, 3>([1, 2, 3, 4, 5, 6], true) == [6, 4, 2]
const assert dec_branch::<6, 3>([1, 2, 3, 4, 5, 6], false) == [1, 3, 5]
const assert dec_branch_fixed([10, 20, 30, 40], false) == [10, 30]
const assert dec_branch_fixed([10, 20, 30, 40], true) == [0, 0]
const assert dec_with_len::<5, 3>([1, 2, 3, 4, 5]) == ([1, 3, 5], 3)
const assert dec_zip_enum([1, 2, 3, 4, 5, 6]) == 21
const assert dec_combinators([1, 2, 3, 4, 5]) == 45
const assert dec_flatten::<3, 3, 4>([[1, 2, 3], [4, 5, 6], [7, 8, 9]]) == [1, 3, 7, 9]
const assert dec_transpose(G35) == [[1, 11], [3, 13], [5, 15]]
const assert dec_bytes([1, 9, 2, 9, 3, 9, 4, 9]) == 0x04030201
const assert dec_fixed_input_sym_stride::<3, 3>([1, 2, 3, 4, 5, 6, 7]) == [1, 4, 7]
const assert dec_enums::<5, 3>(OPS) == [2, 30, 5]
const assert dec_twice::<8, 2, 2>([1, 2, 3, 4, 5, 6, 7, 8]) == [1, 5]
const assert dec_first_two([1, 2, 3, 4]) == 13
const assert dec_singleton([42]) == [42]
const assert B5.half() == [2, 6, 10]
out: u32
impl<const N: u32> Buf<N> {
  const fn make(data: [u32; N]) -> Self {
    Self { data: data }
  }
  const fn half(self) -> [u32; (N + 1) / 2] {
    [x for x in self.data.step_by(2)]
  }
}
fn main() {}
"#;
    parse_checked(source).unwrap_or_else(|e| panic!("{source}\n{e:?}"));
}

#[test]
fn imported_strided_generic_comprehensions_keep_module_stride() {
    let lib = r#"edition "2027"
const STEP: u32 = 2
const fn decimate<const N: u32>(a: [u32; N]) -> [u32; (N + 1) / 2] {
  [x for x in a.step_by(STEP)]
}
const fn ramp<const N: u32>() -> [u32; (N + 1) / 2] {
  [i for i in (0..N).rev().step_by(STEP)]
}
"#;
    let main = r#"edition "2027"
import "dec.rc" as dec
const STEP: u32 = 99
const T: [u32; 3] = dec::decimate([10, 20, 30, 40, 50])
const R: [u32; 3] = dec::ramp::<6>()
const assert T == [10, 30, 50] && R == [5, 3, 1]
out: u32
fn main() { out += T[2] + R[0] }
"#;
    let read = |path: &std::path::Path| -> std::io::Result<String> {
        if path.file_name().unwrap() == "dec.rc" {
            Ok(lib.into())
        } else {
            Err(std::io::ErrorKind::NotFound.into())
        }
    };
    recant_syntax::contracts::parse_file_with(std::path::Path::new("main.rc"), main, &read)
        .unwrap_or_else(|e| panic!("{e:?}"));
}
