#![doc = "Const-generic offset and inclusive range comprehensions."]
use recant_syntax::parse_checked;

fn accept(decls: &str) {
    let source = format!("edition \"2027\"\n{decls}\nout: u32\nfn main() {{}}\n");
    parse_checked(&source).unwrap_or_else(|e| panic!("{source}\n{e:?}"));
}

#[test]
fn offset_inclusive_strided_and_reversed_comprehensions() {
    accept(
        r#"
const BASE: u32 = 1
const TOP: u32 = 16
const WORD_BASE: word = 1
const fn bump(p: u32) -> u32 { p + 1 }
const fn phase<const N: u32, const P: u32, const S: u32>(
  bank: [i32; N],
) -> [i32; (N - P + S - 1) / S] {
  [bank[i] for i in (P..N).step_by(S)]
}
const fn phase_inc<const N: u32, const P: u32, const S: u32>(
  bank: [i32; N],
) -> [i32; (N - P + S - 1) / S] {
  [bank[i] for i in (P..=(N - 1)).step_by(S)]
}
const fn phase_sr<const N: u32, const P: u32, const S: u32>(
  bank: [i32; N],
) -> [i32; (N - P + S - 1) / S] {
  [bank[i] for i in (P..N).step_by(S).rev()]
}
const fn phase_rs<const N: u32, const P: u32, const S: u32>(
  bank: [i32; N],
) -> [i32; (N - P + S - 1) / S] {
  [bank[i] for i in (P..N).rev().step_by(S)]
}
const fn inc_sr<const P: u32, const Q: u32, const S: u32>() -> [u32; (Q - P) / S + 1] {
  [i for i in (P..=Q).step_by(S).rev()]
}
const fn inc_rs<const P: u32, const Q: u32, const S: u32>() -> [u32; (Q - P) / S + 1] {
  [i for i in (P..=Q).rev().step_by(S)]
}
const fn tail_plain<const N: u32>(a: [i32; N]) -> [i32; N - 1] {
  [a[i] for i in 1..N]
}
const fn tail_rev<const N: u32>(a: [i32; N]) -> [i32; N - 1] {
  [a[i] for i in (1..N).rev()]
}
const fn tail_const<const N: u32>() -> [u32; N - 1] {
  [i for i in BASE..N]
}
const fn tail_word<const N: u32>() -> [u32; N - 1] {
  [i for i in WORD_BASE..N]
}
const fn tail_local<const N: u32>() -> [u32; N - 1] {
  let start: u32 = 1
  [i for i in start..N]
}
const fn tail_local_plus<const P: u32, const N: u32>() -> [u32; N - P - 1] {
  let shift: u32 = 1
  [i for i in (P + shift)..N]
}
const fn tail_fixed_len<const N: u32>(prefix: [u32; 2]) -> [u32; N - 2] {
  [i for i in len(prefix)..N]
}
const fn from_param_to_const<const P: u32>() -> [u32; TOP - P] {
  [i for i in P..TOP]
}
const fn from_param_to_const_inc<const P: u32>() -> [u32; 16 - P] {
  [i for i in P..=15]
}
const fn from_param_strided<const P: u32, const S: u32>() -> [u32; (16 - P + S - 1) / S] {
  [i for i in (P..16).step_by(S)]
}
const fn computed_bounds<const P: u32, const N: u32>() -> [u32; N - P - 1] {
  [i for i in bump(P)..N]
}
const fn branched_bounds<const P: u32, const N: u32>() -> [u32; 3] {
  [i for i in (if P == 0 { 1 } else { P })..N]
}
const fn wavelet_odd<const N: u32>(s: [i32; N]) -> [i32; N / 2] {
  [s[i] for i in (1..N).step_by(2)]
}
const fn wavelet_even<const N: u32>(s: [i32; N]) -> [i32; (N + 1) / 2] {
  [s[i] for i in (0..N).step_by(2)]
}
const fn exact_zero_to_n<const N: u32>() -> [u32; N] {
  [i for i in 0..N]
}
const fn exact_zero_to_n_rev<const N: u32>() -> [u32; N] {
  [i for i in (0..N).rev()]
}
const H: [i32; 16] = [-300, -200, 0, 500, 1300, 2300, 3200, 3700, 3700, 3200, 2300, 1300, 500, 0, -200, -300]
const assert phase::<16, 0, 3>(H) == [-300, 500, 3200, 3200, 500, -300]
const assert phase::<16, 1, 3>(H) == [-200, 1300, 3700, 2300, 0]
const assert phase::<16, 2, 3>(H) == [0, 2300, 3700, 1300, -200]
const assert phase_inc::<16, 0, 3>(H) == [-300, 500, 3200, 3200, 500, -300]
const assert phase_inc::<16, 1, 3>(H) == [-200, 1300, 3700, 2300, 0]
const assert phase_inc::<16, 2, 3>(H) == [0, 2300, 3700, 1300, -200]
const assert phase_sr::<16, 1, 3>(H) == [0, 2300, 3700, 1300, -200]
const assert phase_rs::<16, 1, 3>(H) == [-300, 500, 3200, 3200, 500]
const assert phase_sr::<16, 2, 3>(H) == [-200, 1300, 3700, 2300, 0]
const assert phase_rs::<16, 2, 3>(H) == [-300, 500, 3200, 3200, 500]
const assert phase_sr::<16, 2, 50>(H) == [0]
const assert phase_rs::<16, 2, 50>(H) == [-300]
const assert inc_sr::<1, 15, 3>() == [13, 10, 7, 4, 1]
const assert inc_rs::<1, 15, 3>() == [15, 12, 9, 6, 3]
const assert inc_sr::<2, 15, 3>() == [14, 11, 8, 5, 2]
const assert inc_rs::<2, 15, 3>() == [15, 12, 9, 6, 3]
const assert inc_sr::<2, 15, 50>() == [2]
const assert inc_rs::<2, 15, 50>() == [15]
const assert tail_plain([10, 20, 30, 40]) == [20, 30, 40]
const assert tail_rev([10, 20, 30, 40]) == [40, 30, 20]
const assert tail_const::<5>() == [1, 2, 3, 4]
const assert tail_word::<5>() == [1, 2, 3, 4]
const assert tail_local::<5>() == [1, 2, 3, 4]
const assert tail_local_plus::<1, 5>() == [2, 3, 4]
const assert tail_fixed_len::<5>([9, 8]) == [2, 3, 4]
const assert from_param_to_const::<13>() == [13, 14, 15]
const assert from_param_to_const_inc::<13>() == [13, 14, 15]
const assert from_param_strided::<1, 3>() == [1, 4, 7, 10, 13]
const assert computed_bounds::<1, 5>() == [2, 3, 4]
const assert branched_bounds::<0, 4>() == [1, 2, 3]
const assert branched_bounds::<2, 5>() == [2, 3, 4]
const assert wavelet_odd([10, 11, 20, 21, 30, 31]) == [11, 21, 31]
const assert wavelet_even([10, 11, 20, 21, 30, 31]) == [10, 20, 30]
const assert exact_zero_to_n::<4>() == [0, 1, 2, 3]
const assert exact_zero_to_n_rev::<4>() == [3, 2, 1, 0]
"#,
    );
}

#[test]
fn inclusive_endpoints_without_wraparound_and_typed_bounds() {
    accept(
        r#"
const fn u32_top_inc<const P: u32, const Q: u32, const M: u32>() -> [u32; M] {
  [i for i in P..=Q]
}
const fn u32_top_rev<const P: u32, const Q: u32, const M: u32>() -> [u32; M] {
  [i for i in (P..=Q).rev()]
}
const fn u32_top_step_sr<const P: u32, const Q: u32, const S: u32, const M: u32>() -> [u32; M] {
  [i for i in (P..=Q).step_by(S).rev()]
}
const fn u32_top_step_rs<const P: u32, const Q: u32, const S: u32, const M: u32>() -> [u32; M] {
  [i for i in (P..=Q).rev().step_by(S)]
}
const fn u64_top_inc<const K: u32, const M: u32>() -> [u64; M] {
  [i for i in (u64::MAX - (K as u64))..=u64::MAX]
}
const fn u64_wide_step<const P: u32, const M: u32>() -> [u64; M] {
  [i for i in ((P as u64)..=u64::MAX).step_by(u64::MAX)]
}
const fn u64_wide_step_rev<const P: u32, const M: u32>() -> [u64; M] {
  [i for i in ((P as u64)..=u64::MAX).rev().step_by(u64::MAX)]
}
const fn signed_span<const P: u32, const Q: u32, const M: u32>() -> [i32; M] {
  [i for i in (-(P as i32))..=(Q as i32)]
}
const fn signed_neg_lo<const Q: u32, const M: u32>() -> [i32; M] {
  [i for i in (-3)..(Q as i32)]
}
const fn narrow_i8<const P: u32, const Q: u32, const M: u32>() -> [i8; M] {
  [i for i in (P as i8)..=(Q as i8)]
}
const fn narrow_u8<const P: u32, const Q: u32, const M: u32>() -> [u8; M] {
  [i for i in (P as u8)..=(Q as u8)]
}
const fn exact_1024_exc<const P: u32, const N: u32>() -> u32 {
  [i for i in P..N].len()
}
const fn exact_1024_inc<const P: u32, const Q: u32, const S: u32>() -> u32 {
  [i for i in (P..=Q).step_by(S)].len()
}
const assert u32_top_inc::<4294967295, 4294967295, 1>() == [4294967295]
const assert u32_top_inc::<4294967293, 4294967295, 3>() == [4294967293, 4294967294, 4294967295]
const assert u32_top_rev::<4294967293, 4294967295, 3>() == [4294967295, 4294967294, 4294967293]
const assert u32_top_step_sr::<0, 4294967295, 4294967295, 2>() == [4294967295, 0]
const assert u32_top_step_rs::<0, 4294967295, 4294967295, 2>() == [4294967295, 0]
const assert u32_top_step_sr::<1, 4294967295, 4294967295, 1>() == [1]
const assert u32_top_step_rs::<1, 4294967295, 4294967295, 1>() == [4294967295]
const assert u64_top_inc::<2, 3>() == [u64::MAX - 2, u64::MAX - 1, u64::MAX]
const assert u64_wide_step::<0, 2>() == [0, u64::MAX]
const assert u64_wide_step::<1, 1>() == [1]
const assert u64_wide_step_rev::<1, 1>() == [u64::MAX]
const assert signed_span::<2, 1, 4>() == [-2, -1, 0, 1]
const assert signed_neg_lo::<2, 5>() == [-3, -2, -1, 0, 1]
const assert narrow_i8::<126, 127, 2>() == [126, 127]
const assert narrow_u8::<254, 255, 2>() == [254, 255]
const assert exact_1024_exc::<1, 1025>() == 1024
const assert exact_1024_inc::<1, 2047, 2>() == 1024
"#,
    );
}

#[test]
fn nested_combinators_branches_impls_and_imports() {
    let source = r#"edition "2027"
struct Bank<const N: u32> { taps: [i32; N] }
const fn sum_any<const K: u32>(xs: [i32; K]) -> i32 { xs.sum() }
const fn subgrid<const R0: u32, const R1: u32, const C0: u32, const C1: u32, const SR: u32, const SC: u32>(
  g: [[i32; 5]; 4],
) -> [[i32; (C1 - C0 + SC - 1) / SC]; (R1 - R0 + SR - 1) / SR] {
  [[g[r][c] for c in (C0..C1).step_by(SC)] for r in (R0..R1).step_by(SR)]
}
const fn branch_phase<const P: u32, const N: u32, const S: u32>(
  a: [i32; N],
  flip: bool,
) -> [i32; (N - P + S - 1) / S] {
  if flip { [a[i] for i in (P..N).step_by(S).rev()] } else { [a[i] for i in (P..N).step_by(S)] }
}
const fn combine_phases<const N: u32>(a: [i32; N]) -> i32 {
  let odd = [a[i] for i in (1..N).step_by(2)]
  let even = [a[i] for i in (0..N).step_by(2)]
  let both = odd.concat(even)
  let (first, rest) = odd.split_first()
  sum_any(both) + first + rest[0]
}
const fn unpack_two<const P: u32, const N: u32>() -> u32 {
  let [a, b] = [i for i in P..N]
  a * 10 + b
}
const G: [[i32; 5]; 4] = [
  [1, 2, 3, 4, 5],
  [6, 7, 8, 9, 10],
  [11, 12, 13, 14, 15],
  [16, 17, 18, 19, 20],
]
const B: Bank<6> = Bank::<6>::make([10, 20, 30, 40, 50, 60])
const assert subgrid::<1, 4, 1, 5, 2, 2>(G) == [[7, 9], [17, 19]]
const assert branch_phase::<1, 6, 2>([10, 20, 30, 40, 50, 60], false) == [20, 40, 60]
const assert branch_phase::<1, 6, 2>([10, 20, 30, 40, 50, 60], true) == [60, 40, 20]
const assert combine_phases([1, 2, 3, 4, 5, 6]) == 27
const assert unpack_two::<3, 5>() == 34
const assert B.phase::<1, 2>() == [20, 40, 60]
out: u32
impl<const N: u32> Bank<N> {
  const fn make(taps: [i32; N]) -> Self {
    Self { taps: taps }
  }
  const fn phase<const P: u32, const S: u32>(self) -> [i32; (N - P + S - 1) / S] {
    [self.taps[i] for i in (P..N).step_by(S)]
  }
}
fn main() {}
"#;
    parse_checked(source).unwrap_or_else(|e| panic!("{source}\n{e:?}"));
    let lib = r#"edition "2027"
const START: u32 = 1
const STEP: u32 = 3
const fn slice_mod<const N: u32>(a: [i32; N]) -> [i32; (N - START + STEP - 1) / STEP] {
  [a[i] for i in (START..N).step_by(STEP)]
}
const fn inc_mod<const N: u32>() -> [u32; (N - START) / STEP + 1] {
  [i for i in (START..=N).rev().step_by(STEP)]
}
"#;
    let main = r#"edition "2027"
import "off.rc" as off
const START: u32 = 99
const STEP: u32 = 99
const V: [i32; 3] = off::slice_mod([10, 20, 30, 40, 50, 60, 70, 80])
const R: [u32; 3] = off::inc_mod::<7>()
const assert V == [20, 50, 80] && R == [7, 4, 1]
out: i32
fn main() { out += V[2] }
"#;
    let read = |path: &std::path::Path| -> std::io::Result<String> {
        if path.file_name().unwrap() == "off.rc" {
            Ok(lib.into())
        } else {
            Err(std::io::ErrorKind::NotFound.into())
        }
    };
    recant_syntax::contracts::parse_file_with(std::path::Path::new("main.rc"), main, &read)
        .unwrap_or_else(|e| panic!("{e:?}"));
}

#[test]
fn word_range_bounds_valid_cases_explicit_casts_and_const_for() {
    accept(
        r#"
const WORD_ZERO: word = 0
const WORD_5: word = 5
const WORD_127: word = 127
const WORD_128: word = 128
const WORD_200: word = 200
const WORD_55: word = 55
const WORD_254: word = 254
const WORD_255: word = 255
const WORD_256: word = 256
const WORD_32767: word = 32767
const WORD_I32_MAX: word = 2147483647
const WORD_U32_MAX: word = 4294967295
const fn mk_word(k: word) -> word { k + 1 }
const fn keep_word(w: word) -> word { w + 1 }
const fn cast_u8(w: word) -> u8 { w as u8 }
const fn u8_inc_hi<const START: u32>() -> [u8; 16] { [i for i in (START as u8)..=WORD_255] }
const fn u8_exc_hi<const START: u32>() -> [u8; 2] { [i for i in (START as u8)..WORD_255] }
const fn u8_inc_lo<const END: u32>() -> [u8; 2] { [i for i in WORD_254..=(END as u8)] }
const fn u8_exc_lo<const END: u32>() -> [u8; 1] { [i for i in WORD_254..(END as u8)] }
const fn u8_computed_hi<const START: u32>() -> [u8; 2] { [i for i in (START as u8)..=(WORD_200 + WORD_55)] }
const fn u8_computed_lo<const END: u32>() -> [u8; 2] { [i for i in (WORD_200 + 54)..=(END as u8)] }
const fn u8_call_hi<const START: u32>() -> [u8; 2] { [i for i in (START as u8)..=mk_word(254)] }
const fn u16_inc_hi<const START: u32>() -> [u16; 16] { [i for i in (START as u16)..=WORD_256] }
const fn u16_exc_hi<const START: u32>() -> [u16; 2] { [i for i in (START as u16)..WORD_256] }
const fn u16_inc_lo<const END: u32>() -> [u16; 2] { [i for i in WORD_256..=(END as u16)] }
const fn u16_cast_hi<const START: u32>() -> [u16; 16] { [i for i in (START as u16)..=(256 as u16)] }
const fn u8_explicit_wrap<const START: u32>() -> [u8; 1] { [i for i in (START as u8)..=(WORD_256 as u8)] }
const fn i8_inc_hi<const START: u32>() -> [i8; 2] { [i for i in (START as i8)..=WORD_127] }
const fn i8_inc_lo<const END: u32>() -> [i8; 2] { [i for i in WORD_5..=(END as i8)] }
const fn i8_exc_lo<const END: u32>() -> [i8; 1] { [i for i in WORD_5..(END as i8)] }
const fn i8_neg_to_word() -> [i8; 4] { [i for i in (-2 as i8)..=(1 as word)] }
const fn i8_explicit_wrap() -> [i8; 1] { [i for i in (-128 as i8)..=(WORD_128 as i8)] }
const fn i16_top() -> [i16; 2] { [i for i in (32766 as i16)..=WORD_32767] }
const fn i32_top() -> [i32; 2] { [i for i in (2147483646 as i32)..=WORD_I32_MAX] }
const fn u32_top() -> [u32; 2] { [i for i in (4294967294 as u32)..=WORD_U32_MAX] }
const fn zero_word_exact<const N: u32>() -> [u32; N] { [i for i in WORD_ZERO..N] }
const fn for_u8_hi<const START: u32>() -> u32 {
  let mut s: u32 = 0
  for i in (START as u8)..=WORD_255 { s += (i as u32) }
  s
}
const fn for_i8_lo<const END: u32>() -> i32 {
  let mut s: i32 = 0
  for i in WORD_5..=(END as i8) { s += (i as i32) }
  s
}
const fn for_u8_param(start: u8, last: word) -> u32 {
  let mut s: u32 = 0
  for i in start..=last { s += (i as u32) }
  s
}
const fn for_u16_hi<const START: u32>() -> u32 {
  let mut s: u32 = 0
  for i in (START as u16)..=WORD_256 { s += (i as u32) }
  s
}
const FIXED_U8: [u8; 2] = [i for i in (254 as u8)..=WORD_255]
const FIXED_U16: [u16; 2] = [i for i in (255 as u16)..=WORD_256]
const KEEP_W: word = keep_word(WORD_256)
const assert u8_inc_hi::<240>()[0] == 240 && u8_inc_hi::<240>()[15] == 255
const assert u8_exc_hi::<253>() == [253, 254]
const assert u8_inc_lo::<255>() == [254, 255]
const assert u8_exc_lo::<255>() == [254]
const assert u8_computed_hi::<254>() == [254, 255]
const assert u8_computed_lo::<255>() == [254, 255]
const assert u8_call_hi::<254>() == [254, 255]
const assert u16_inc_hi::<241>()[0] == 241 && u16_inc_hi::<241>()[15] == 256
const assert u16_exc_hi::<254>() == [254, 255]
const assert u16_inc_lo::<257>() == [256, 257]
const assert u16_cast_hi::<241>()[15] == 256
const assert u8_explicit_wrap::<0>() == [0]
const assert i8_inc_hi::<126>() == [126, 127]
const assert i8_inc_lo::<6>() == [5, 6]
const assert i8_exc_lo::<6>() == [5]
const assert i8_neg_to_word() == [-2, -1, 0, 1]
const assert i8_explicit_wrap() == [-128]
const assert i16_top() == [32766, 32767]
const assert i32_top() == [2147483646, 2147483647]
const assert u32_top() == [4294967294, 4294967295]
const assert zero_word_exact::<3>() == [0, 1, 2]
const assert FIXED_U8 == [254, 255]
const assert FIXED_U16 == [255, 256]
const assert for_u8_hi::<254>() == 509
const assert for_i8_lo::<6>() == 11
const assert for_u8_param(254, 255) == 509
const assert for_u16_hi::<255>() == 511
const assert KEEP_W == 257
const assert cast_u8(WORD_256) == 0
"#,
    );
}
