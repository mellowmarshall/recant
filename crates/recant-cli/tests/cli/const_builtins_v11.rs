use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const KERNEL: &str = r#"edition "2027"

struct Point { x: u32, y: u32 }

const GRID: [[u32; 3]; 2] = [[1, 2, 3], [4, 5, 6]]
const PG: [[Point; 2]; 1] = [[Point { x: 1, y: 2 }, Point { x: 3, y: 4 }]]
const CUBE: [[[u16; 2]; 3]; 4] = [[[1, 2]; 3]; 4]
const LIMBS: [u32; 3] = [0xffffffff, 0xffffffff, 7]
const fn flip<const R: u32, const C: u32>(a: [[u32; C]; R]) -> [[u32; R]; C] {
  a.transpose()
}
const fn scale(limbs: [u32; 3], by: u32) -> [u32; 3] {
  let mut result = limbs
  let mut carry: u32 = 0
  let mut at = 0
  while at < 3 {
    let (low, high) = limbs[at].carrying_mul(by, carry)
    result[at] = low
    carry = high
    at += 1
  }
  result
}
const fn span(deltas: [i16; 3]) -> i16 {
  let mut total: i16 = 0
  for delta in deltas {
    let (size, wrapped) = delta.overflowing_abs()
    if !wrapped {
      total += size + delta.wrapping_abs().unbounded_shr(16)
    }
  }
  total
}
const fn mix(x: u32, rounds: u32) -> u32 {
  let mut state = x
  let mut round = 0
  while round < rounds {
    let (low, high) = state.widening_mul(0x9e3779b9)
    state = low.wrapping_shl(round) ^ high.wrapping_shr(round) ^ state.unbounded_shl(round)
    round += 1
  }
  state
}
const TURNED: [[u32; 2]; 3] = GRID.transpose()
const SCALED: [u32; 3] = scale(LIMBS, 0xffffffff)
const MIXED: u32 = mix(1, 12)
const assert TURNED == [[1, 4], [2, 5], [3, 6]] && flip(GRID) == TURNED && flip(TURNED) == GRID
const assert PG.transpose()[1][0].x == 3 && CUBE.transpose().len() == 3 && CUBE.transpose()[0].len() == 4
const assert SCALED == [1, 0xffffffff, 0xfffffff7] && span([-7, 4, i16::MIN]) == 11 && MIXED == 1945301988
const assert u64::MAX.carrying_mul(u64::MAX, u64::MAX) == (0, u64::MAX) && (200 as u8).widening_mul(200) == (64, 156)
const assert i8::MIN.wrapping_abs() == i8::MIN && i8::MIN.overflowing_abs() == (i8::MIN, true)
const assert (1 as u8).wrapping_shl(9) == 2 && (-8 as i8).wrapping_shr(9) == -4 && (1 as u8).overflowing_shl(8) == (1, true)
const assert (-1 as i8).unbounded_shr(8) == -1 && (1 as u8).unbounded_shl(8) == 0 && 1.unbounded_shl(31) == 0x80000000

out: u32
total: u32
fn main() {
  out += TURNED[2][1] + SCALED[2].count_ones() + GRID.transpose().len() + (3 as u32).widening_mul(5).0
  total += MIXED.overflowing_shr(24).0 + PG.transpose()[1][0].y + (1 as u32).unbounded_shl(4)
}
// run: [0, 0] -> [55, 135]
"#;

#[test]
fn const_builtins_v11_kernel_runs_forward_and_backward_on_both_engines() {
    let file = Temp::with("const-builtins-v11.rc", KERNEL);
    let path = file.path().to_str().unwrap();
    for args in [
        vec!["check", path],
        vec!["test", path, "--engine", "both", "--opt"],
        vec!["fmt", "--check", path],
    ] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{args:?}: {result:?}");
    }
    let named = recant(&["run", path, "--named"]);
    assert_eq!(named.code, Exit::Ok, "{named:?}");
    assert_eq!(named.out.trim(), "[55, 135]\nout = 55\ntotal = 135");
    let both = recant(&["run", path, "--engine", "both", "--round-trip"]);
    assert_eq!(both.code, Exit::Ok, "{both:?}");
    assert_eq!(
        both.out.trim(),
        "mir: [55, 135]\nroundtrip: ok\nemu: [55, 135]\nroundtrip: ok\nengines: match"
    );
}

#[test]
fn const_builtins_v11_reports_invalid_const_diagnostics() {
    for (declaration, message) in [
        (
            "const K = (5 as i8).widening_mul(2)",
            "`.widening_mul()` requires an unsigned u8, u16, u32, or u64 receiver",
        ),
        (
            "const K = i64::MAX.carrying_mul(2, 1)",
            "`.carrying_mul()` requires an unsigned u8, u16, u32, or u64 receiver",
        ),
        (
            "const K = (-5).widening_mul(2)",
            "`.widening_mul()` needs a typed integer receiver",
        ),
        (
            "const K = 5.carrying_mul(2, 4294967296)",
            "`.carrying_mul()` needs a typed integer receiver",
        ),
        (
            "const K = (5 as u8).widening_mul(2 as u16)",
            "type mismatch",
        ),
        (
            "const K = 5.carrying_mul(2, true)",
            "requires an integer receiver, not bool",
        ),
        (
            "const fn k(flag: bool) -> bool { flag.widening_mul(flag).0 }",
            "requires an integer receiver, not bool",
        ),
        (
            "const K = 5.widening_mul()",
            "expects 1 argument(s), found 0",
        ),
        (
            "const K = 5.carrying_mul(2)",
            "expects 2 argument(s), found 1",
        ),
        (
            "const K = 5.widening_mul::<1>(2)",
            "takes no const arguments",
        ),
        (
            "const K = (5 as u8).wrapping_abs()",
            "`.wrapping_abs()` requires a signed i8, i16, i32, or i64 receiver",
        ),
        (
            "const K = u64::MAX.overflowing_abs()",
            "`.overflowing_abs()` requires a signed i8, i16, i32, or i64 receiver",
        ),
        (
            "const K = (-5).wrapping_abs()",
            "`.wrapping_abs()` requires a signed i8, i16, i32, or i64 receiver",
        ),
        (
            "const fn k(flag: bool) -> bool { flag.overflowing_abs().1 }",
            "requires an integer receiver, not bool",
        ),
        (
            "const K = i8::MIN.wrapping_abs(1)",
            "expects 0 argument(s), found 1",
        ),
        (
            "const K = (5 as u8).wrapping_shl(-1)",
            "const argument is outside u32 range",
        ),
        (
            "const K = (5 as i64).unbounded_shr(4294967296)",
            "const argument is outside u32 range",
        ),
        (
            "const K = (5 as u8).overflowing_shl(1 as i32)",
            "expected a u32 const argument",
        ),
        (
            "const K = (5 as u8).wrapping_shr(1 as u8)",
            "expected a u32 const argument",
        ),
        (
            "const K = 5.unbounded_shl([1])",
            "expected a constant scalar",
        ),
        (
            "const fn k(flag: bool) -> bool { flag.overflowing_shr(1).1 }",
            "requires an integer receiver, not bool",
        ),
        (
            "const K = (-5).wrapping_shr(1)",
            "`.wrapping_shr()` needs a typed integer receiver",
        ),
        (
            "const K = 5.unbounded_shr()",
            "expects 1 argument(s), found 0",
        ),
        (
            "const K = 5.overflowing_shl::<1>(1)",
            "takes no const arguments",
        ),
        (
            "const K = [1, 2, 3, 4].transpose()",
            "`.transpose()` requires a two-dimensional array receiver",
        ),
        (
            "const K = b\"ab\".transpose()",
            "`.transpose()` requires a two-dimensional array receiver",
        ),
        (
            "const K = 7.transpose()",
            "`.transpose()` requires a two-dimensional array receiver",
        ),
        (
            "const K = [[1, 2], [3, 4]].transpose(1)",
            "expects 0 argument(s), found 1",
        ),
        (
            "const K = [[1, 2], [3, 4]].transpose::<1>()",
            "takes no const arguments",
        ),
        (
            "const fn k<const N: u32>(a: [u32; N]) -> u32 { a.transpose().len() }",
            "`.transpose()` requires a two-dimensional array receiver",
        ),
        (
            "const K: [[u32; 2]; 2] = [[1, 2, 3], [4, 5, 6]].transpose()",
            "mismatch",
        ),
    ] {
        let source =
            format!("edition \"2027\"\n{declaration}\nout: u32\nfn main() {{\n  out += 1\n}}\n");
        let file = Temp::with("const-builtins-v11-invalid.rc", &source);
        let result = recant(&["check", file.path().to_str().unwrap()]);
        assert_ne!(result.code, Exit::Ok, "{declaration}: {result:?}");
        let text = format!("{}{}", result.out, result.err);
        assert!(text.contains("R-WF-017"), "{declaration}: {text}");
        assert!(text.contains(message), "{declaration}: {text}");
        assert!(!text.contains("panicked"), "{declaration}: {text}");
    }
}
