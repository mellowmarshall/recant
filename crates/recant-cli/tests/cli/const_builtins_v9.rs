use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const KERNEL: &str = r#"edition "2027"

struct Frame { rows: [[u8; 2]; 2], tag: ([u8; 2], u32) }

const LIMBS: [[u32; 2]; 2] = [[0xFFFFFFFF, 1], [1, 2]]
const PAIR: ([u8; 3], u32) = ([1, 2, 3], 7)
const ROWS: [([u8; 2], u32); 2] = [([1, 2], 3), ([4, 5], 6)]
const FRAME: Frame = Frame { rows: [[1, 2], [3, 4]], tag: ([5, 6], 7) }
const WORDS: [u8; u64::BYTES] = [0xA5; u64::BYTES]
const fn add(a: [u32; 2], b: [u32; 2]) -> ([u32; 2], bool) {
  let (low, carry) = a[0].carrying_add(b[0], false)
  let (high, lost) = a[1].carrying_add(b[1], carry)
  ([low, high], lost)
}
const fn sub(a: [u32; 2], b: [u32; 2]) -> ([u32; 2], bool) {
  let low = a[0].borrowing_sub(b[0], false)
  let high = a[1].borrowing_sub(b[1], low.1)
  ([low.0, high.0], high.1)
}
const fn checked(a: i8, b: i8) -> i32 {
  let (sum, over) = a.overflowing_add(b)
  if over || a.overflowing_mul(b).1 || b.overflowing_neg().1 {
    -1
  } else {
    sum as i32 + a.overflowing_sub(b).0 as i32
  }
}
const fn bytes(n: u32) -> u32 {
  match n {
    u8::BYTES => 8,
    u16::BYTES..=u32::BYTES => 32,
    u64::BYTES => 64,
    _ => 0,
  }
}
const SUM: ([u32; 2], bool) = add(LIMBS[0], LIMBS[1])
const BACK: ([u32; 2], bool) = sub(SUM.0, LIMBS[1])
const BITS: u32 = LIMBS[0][0].count_ones() + ROWS[1].0[1].count_ones() + FRAME.rows[1][0].count_ones()
const SIZES: u32 = PAIR.0.len() + ROWS[0].0.len() + FRAME.tag.0.len() + PAIR.1.count_ones()
const assert SUM == ([0, 4], false) && BACK.0 == LIMBS[0] && !BACK.1
const assert sub(LIMBS[1], LIMBS[0]) == ([2, 0], false) && sub([0, 0], [1, 0]) == ([0xFFFFFFFF, 0xFFFFFFFF], true)
const assert checked(10, 5) == 20 && checked(100, 28) == -1 && checked(1, i8::MIN) == -1
const assert bytes(i8::BYTES) == 8 && bytes(3) == 32 && bytes(i64::BYTES) == 64 && WORDS.len() == 8
const assert u64::BYTES.count_ones() == 1 && BITS == 36 && SIZES == 10
const assert (250 as u8).overflowing_add(10) == (4, true) && u64::MAX.carrying_add(u64::MAX, true) == (u64::MAX, true)

out: u32
total: u32
fn main() {
  out += SUM.0[1] + BITS + u32::BYTES
  total += SIZES + LIMBS[1][1].overflowing_sub(3).0.count_ones() + FRAME.tag.1.count_ones()
}
// run: [0, 0] -> [44, 45]
"#;

#[test]
fn const_builtins_v9_limb_arithmetic_runs_forward_and_backward_on_both_engines() {
    let file = Temp::with("const-builtins-v9.rc", KERNEL);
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
    assert_eq!(named.out.trim(), "[44, 45]\nout = 44\ntotal = 45");
    let both = recant(&["run", path, "--engine", "both", "--round-trip"]);
    assert_eq!(both.code, Exit::Ok, "{both:?}");
    assert_eq!(
        both.out.trim(),
        "mir: [44, 45]\nroundtrip: ok\nemu: [44, 45]\nroundtrip: ok\nengines: match"
    );
}

#[test]
fn const_builtins_v9_reports_invalid_const_and_syntax_diagnostics() {
    for (declaration, statement, code, message) in [
        (
            "const K = bool::BYTES",
            "out += 1",
            "R-WF-017",
            "expected MIN, MAX, BITS, or BYTES",
        ),
        (
            "const K = (1 as i8).carrying_add(1, true)",
            "out += 1",
            "R-WF-017",
            "`.carrying_add()` requires an unsigned u8, u16, u32, or u64 receiver",
        ),
        (
            "const K = (1 as i64).borrowing_sub(1, false)",
            "out += 1",
            "R-WF-017",
            "`.borrowing_sub()` requires an unsigned u8, u16, u32, or u64 receiver",
        ),
        (
            "const K = (1 as u8).carrying_add(1, 1)",
            "out += 1",
            "R-WF-017",
            "`.carrying_add(rhs, carry)` requires a bool carry",
        ),
        (
            "const K = (1 as u8).borrowing_sub(1, 0)",
            "out += 1",
            "R-WF-017",
            "`.borrowing_sub(rhs, borrow)` requires a bool borrow",
        ),
        (
            "const K = (1 as u8).overflowing_add(1 as u16)",
            "out += 1",
            "R-WF-017",
            "type mismatch",
        ),
        (
            "const K = (1 as u8).overflowing_add()",
            "out += 1",
            "R-WF-017",
            "expects 1 argument(s), found 0",
        ),
        (
            "const K = (1 as u8).overflowing_neg::<1>()",
            "out += 1",
            "R-WF-017",
            "takes no const arguments",
        ),
        (
            "const K = 0x100000000.overflowing_mul(2)",
            "out += 1",
            "R-WF-017",
            "needs a typed integer receiver",
        ),
        (
            "const K = [1, 2].overflowing_neg()",
            "out += 1",
            "R-WF-017",
            "requires an integer scalar receiver",
        ),
        (
            "const fn k(flag: bool) -> (bool, bool) { flag.overflowing_sub(flag) }",
            "out += 1",
            "R-WF-017",
            "requires an integer receiver, not bool",
        ),
        (
            "struct S { v: u32 }\ngrid: [[u32; 2]; 2]",
            "cant grid[0][1].bump()",
            "R-SYN-001",
            "expected \".\"",
        ),
        (
            "struct S { v: u32 }\nduo: (S, u32)",
            "cant duo.0.bump()",
            "R-SYN-001",
            "expected \".\"",
        ),
        (
            "grid: [[u32; 2]; 2]",
            "out += grid[0][1].count_ones()",
            "R-WF-017",
            "not constant",
        ),
    ] {
        let source =
            format!("edition \"2027\"\n{declaration}\nout: u32\nfn main() {{\n  {statement}\n}}\n");
        let file = Temp::with("const-builtins-v9-invalid.rc", &source);
        let result = recant(&["check", file.path().to_str().unwrap()]);
        assert_ne!(result.code, Exit::Ok, "{declaration}: {result:?}");
        let text = format!("{}{}", result.out, result.err);
        assert!(text.contains(code), "{declaration}: {text}");
        assert!(text.contains(message), "{declaration}: {text}");
        assert!(!text.contains("panicked"), "{declaration}: {text}");
    }
}
