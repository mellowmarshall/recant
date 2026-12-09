use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const KERNEL: &str = r#"edition "2027"

struct Point { x: u32, y: u32 }

const PS: [Point; 3] = [Point { x: 1, y: 2 }, Point { x: 3, y: 4 }, Point { x: 5, y: 6 }]
const WS: [u32; 3] = [10, 20, 30]
const GRID: [[u8; 2]; 3] = [[1, 2], [3, 4], [5, 6]]
const DELTAS: [i16; 4] = [-7, 4, -32768, 9]
const fn fold<const N: u32>(items: [u32; N]) -> u32 {
  let (first, rest) = items.split_first()
  let (lead, last) = items.split_last()
  first + rest.len() + lead.first() + last
}
const fn span(deltas: [i16; 4]) -> u32 {
  let mut total = 0
  for delta in deltas {
    if delta.is_negative() {
      total += delta.unsigned_abs() as u32
    } else if delta.is_positive() {
      total += delta.saturating_neg().saturating_abs() as u32
    }
  }
  total
}
const fn wrap(index: i32, len: i32) -> u32 {
  index.rem_euclid(len) as u32 + index.div_euclid(len).unsigned_abs()
}
const fn token(text: [u8; 4]) -> u32 {
  let (mark, name) = text.split_first()
  let (body, stop) = name.split_last()
  if mark.is_ascii_punctuation() && body.is_ascii_graphic() && stop.is_ascii_control() {
    body.len()
  } else {
    0
  }
}
const FOLD: u32 = fold(WS)
const SPAN: u32 = span(DELTAS)
const HEAD: u32 = PS.split_first().0.x + PS.split_first().1.len()
const TAIL: u32 = PS.split_last().0.first().x + PS.split_last().1.x
const assert FOLD == 10 + 2 + 10 + 30 && SPAN == 7 + 4 + 32768 + 9 && HEAD == 3 && TAIL == 6
const assert wrap(-7, 4) == 1 + 2 && wrap(7, 4) == 3 + 1 && token([35, 97, 98, 10]) == 2
const assert WS.split_first() == (10, [20, 30]) && GRID.split_last() == ([[1, 2], [3, 4]], [5, 6])
const assert b"x".split_first().0 == 'x' && b"x".split_first().1 == b"" && b"x".split_last().0 == b""
const assert i8::MIN.unsigned_abs() == 128 && i64::MIN.unsigned_abs() == 9223372036854775808
const assert i8::MIN.saturating_abs() == i8::MAX && i64::MIN.saturating_neg() == i64::MAX
const assert (-7 as i32).div_euclid(4) == -2 && (-7 as i32).rem_euclid(4) == 1 && 7.div_euclid(2) == 3
const assert b"\t\n".is_ascii_control() && b"a!".is_ascii_graphic() && b"!?".is_ascii_punctuation()

out: u32
total: u32
fn main() {
  out += FOLD + HEAD + i32::MIN.unsigned_abs().leading_zeros()
  total += TAIL + SPAN.rem_euclid(1000) + GRID.split_first().0.len()
}
// run: [0, 0] -> [55, 796]
"#;

#[test]
fn const_builtins_v10_kernel_runs_forward_and_backward_on_both_engines() {
    let file = Temp::with("const-builtins-v10.rc", KERNEL);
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
    assert_eq!(named.out.trim(), "[55, 796]\nout = 55\ntotal = 796");
    let both = recant(&["run", path, "--engine", "both", "--round-trip"]);
    assert_eq!(both.code, Exit::Ok, "{both:?}");
    assert_eq!(
        both.out.trim(),
        "mir: [55, 796]\nroundtrip: ok\nemu: [55, 796]\nroundtrip: ok\nengines: match"
    );
}

#[test]
fn const_builtins_v10_reports_invalid_const_diagnostics() {
    for (declaration, message) in [
        (
            "const K = (5 as u8).is_positive()",
            "`.is_positive()` requires a signed i8, i16, i32, or i64 receiver",
        ),
        (
            "const K = 5.is_negative()",
            "`.is_negative()` requires a signed i8, i16, i32, or i64 receiver",
        ),
        (
            "const K = u64::MAX.unsigned_abs()",
            "`.unsigned_abs()` requires a signed i8, i16, i32, or i64 receiver",
        ),
        (
            "const K = (-5).saturating_abs()",
            "`.saturating_abs()` requires a signed i8, i16, i32, or i64 receiver",
        ),
        (
            "const fn k(flag: bool) -> bool { flag.saturating_neg() }",
            "requires an integer receiver, not bool",
        ),
        (
            "const K = (7 as u8).div_euclid(0)",
            "`.div_euclid()` with a zero divisor is undefined",
        ),
        (
            "const K = 7.rem_euclid(0)",
            "`.rem_euclid()` with a zero divisor is undefined",
        ),
        (
            "const K = i8::MIN.div_euclid(-1)",
            "`.div_euclid()` overflows the receiver type",
        ),
        (
            "const K = i64::MIN.rem_euclid(-1)",
            "`.rem_euclid()` overflows the receiver type",
        ),
        ("const K = (1 as i8).div_euclid(1 as i16)", "type mismatch"),
        (
            "const K = (-7).div_euclid(2)",
            "needs a typed integer receiver",
        ),
        ("const K = 7.div_euclid::<1>(2)", "takes no const arguments"),
        ("const K = 7.rem_euclid()", "expects 1 argument(s), found 0"),
        (
            "const fn k(flag: bool) -> bool { flag.div_euclid(flag) }",
            "requires an integer receiver, not bool",
        ),
        (
            "const K = (300 as u16).is_ascii_graphic()",
            "`.is_ascii_graphic()` requires a u8, [u8; N], or byte string receiver",
        ),
        (
            "const K = [1 as u32, 2].is_ascii_control()",
            "`.is_ascii_control()` requires a u8, [u8; N], or byte string receiver",
        ),
        (
            "const K = (1 as i8).is_ascii_punctuation()",
            "`.is_ascii_punctuation()` requires a u8, [u8; N], or byte string receiver",
        ),
        (
            "const K = [7].split_first()",
            "`.split_first()` would produce a zero-length array",
        ),
        (
            "const K = [7].split_last()",
            "`.split_last()` would produce a zero-length array",
        ),
        (
            "const K = b\"\".split_first()",
            "`.split_first()` cannot take an empty byte string",
        ),
        (
            "const K = b\"\".split_last()",
            "`.split_last()` cannot take an empty byte string",
        ),
        (
            "const K = 7.split_first()",
            "`.split_first()` requires a constant array or byte string receiver",
        ),
        (
            "const K = [1, 2].split_last(1)",
            "expects 0 argument(s), found 1",
        ),
        (
            "const K = [1, 2].split_first::<1>()",
            "takes no const arguments",
        ),
        (
            "const fn k<const N: u32>(a: [u32; N]) -> u32 { a.split_first().0 }\nconst K = k([1])",
            "`.split_first()` would produce a zero-length array",
        ),
    ] {
        let source =
            format!("edition \"2027\"\n{declaration}\nout: u32\nfn main() {{\n  out += 1\n}}\n");
        let file = Temp::with("const-builtins-v10-invalid.rc", &source);
        let result = recant(&["check", file.path().to_str().unwrap()]);
        assert_ne!(result.code, Exit::Ok, "{declaration}: {result:?}");
        let text = format!("{}{}", result.out, result.err);
        assert!(text.contains("R-WF-017"), "{declaration}: {text}");
        assert!(text.contains(message), "{declaration}: {text}");
        assert!(!text.contains("panicked"), "{declaration}: {text}");
    }
}
