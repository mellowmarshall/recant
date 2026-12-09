use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const KERNEL: &str = r#"edition "2027"

struct Arr { arr: [u32; 2], n: u8 }

const ROWS: [([u32; 2], u8); 2] = [([1, 2], 3), ([4, 5], 6)]
const PS: [Arr; 2] = [Arr { arr: [1, 2], n: 3 }, Arr { arr: [4, 5], n: 6 }]
const DEEP: [([[u32; 3]; 2], u8); 1] = [([[1, 2, 3], [4, 5, 6]], 7)]
const PAIR = (b"hi", 42 as u32)
const WORDS = [(b"add", 1), (b"sub", 2), (b"xor", 3)]
const CELL = ROWS[0].0[1]
const SIZES: [u32; ROWS[0].0[1]] = [PS[0].arr[1], DEEP[0].0[1][2]]
const fn opcode(name: u32) -> u32 {
  let mut found = 0
  for (word, code) in WORDS {
    if word[0] == name {
      found = code + word.len()
    }
  }
  found
}
const fn header(k: u32) -> u32 {
  let (first, rest) = b"abc".split_first()
  let ((x, y), n) = ((b"a", b"bc"), k)
  let mut entry = (b"hi", k)
  if (first, rest) == ('a', b"bc") {
    entry = (b"wide", entry.1 + n)
  }
  entry.0.len() + x.len() + y.len() + entry.1
}
const fn cell(i: u32, j: u32) -> u32 {
  let rows = ROWS
  let ps = PS
  match rows[i].0[j] {
    ROWS[1].0[1] => ps[i].arr[j] + rows[i].0[j],
    _ => rows[i].0[j],
  }
}
const assert b"abc".split_first() == ('a', b"bc") && b"abc".split_last() == (b"ab", 'c')
const assert b"ab".split_at::<1>() == (b"a", b"b") && b"x".split_first() == ('x', b"")
const assert (b"hi", 1) == (b"hi", 1) && (b"hi", 1) != (b"ho", 1) && PAIR == (b"hi", 42)
const assert PAIR.0.len() == 2 && PAIR.0.is_ascii_lowercase() && (b"hi", 1).0[1] == 'i'
const assert CELL == 2 && SIZES == [2, 6] && ROWS[1].0[0] + PS[1].arr[1] == 9
const assert opcode('x') == 6 && header(3) == 13 && cell(1, 1) == 10 && cell(0, 0) == 1

out: u32
total: u32
fn main() {
  out += ROWS[0].0[1] + PS[1].arr[0] + DEEP[0].0[1][2] + PAIR.1 + opcode('s')
  total += header(3) + cell(1, 1) + SIZES[1] + (b"hi", CELL).1 + WORDS[2].0.len()
}
// run: [0, 0] -> [59, 34]
"#;

#[test]
fn const_builtins_v12_kernel_runs_forward_and_backward_on_both_engines() {
    let file = Temp::with("const-builtins-v12.rc", KERNEL);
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
    assert_eq!(named.out.trim(), "[59, 34]\nout = 59\ntotal = 34");
    let both = recant(&["run", path, "--engine", "both", "--round-trip"]);
    assert_eq!(both.code, Exit::Ok, "{both:?}");
    assert_eq!(
        both.out.trim(),
        "mir: [59, 34]\nroundtrip: ok\nemu: [59, 34]\nroundtrip: ok\nengines: match"
    );
}

const TYPED: &str = r#"edition "2027"

struct Hdr { magic: [u8; 4], ver: u8 }

const P: ([u8; 2], u32) = (b"hi", 1)
const G: [[u8; 2]; 2] = [b"ab", b"cd"]
const H: Hdr = Hdr { magic: b"RECA", ver: 1 }
const B: [u8; 2] = b"ok"
const fn split_pair() -> ([u8; 2], [u8; 2]) {
  b"abcd".split_at::<2>()
}
const fn split_head() -> (u8, [u8; 2]) {
  b"abc".split_first()
}
const fn tag(p: ([u8; 2], u32)) -> u8 {
  p.0[0]
}
const fn checksum(h: Hdr, salt: [u8; 2]) -> u32 {
  let pair: ([u8; 2], u32) = (b"hi", 1)
  let mut sum: u32 = pair.1
  for byte in h.magic {
    sum = sum.wrapping_pow(2).wrapping_rem(65521) + byte as u32
  }
  for byte in salt {
    sum = sum.wrapping_div(3) + byte.cast_signed().cast_unsigned() as u32
  }
  sum
}
const fn fold(values: [i16; 4], exp: u32) -> i16 {
  let mut total: i16 = 0
  for value in values {
    let (raised, lost) = value.overflowing_pow(exp)
    if lost {
      total = total.wrapping_div_euclid(-3) + value.saturating_pow(exp).wrapping_rem_euclid(7)
    } else {
      total += raised.wrapping_rem(100)
    }
  }
  total
}
const SUM: u32 = checksum(H, B)
const FOLDED: i16 = fold([3, -4, 200, i16::MIN], 3)
const assert P == (b"hi", 1) && (b"hi", 1) == (['h' as u8, 'i' as u8], 1) && tag(P) == 'h' && tag((b"yo", 2)) == 'y'
const assert G == [b"ab", b"cd"] && G[1] == b"cd" && H.magic == b"RECA" && B != b"no"
const assert split_pair() == (b"ab", b"cd") && split_head() == ('a', b"bc")
const assert (255 as u8).cast_signed() == -1 && u64::MAX.cast_signed() == -1 && (0x80 as u8).cast_signed() == i8::MIN
const assert (-1 as i8).cast_unsigned() == 255 && i64::MIN.cast_unsigned() == 0x8000000000000000
const assert (-2 as i8).wrapping_pow(7) == -128 && (2 as u64).wrapping_pow(64) == 0
const assert (-2 as i8).saturating_pow(8) == 127 && (-2 as i8).saturating_pow(9) == -128
const assert (-128 as i8).overflowing_pow(2) == (0, true) && (1 as u8).overflowing_pow(u32::MAX) == (1, false)
const assert i8::MIN.wrapping_div(-1) == i8::MIN && i64::MIN.wrapping_rem(-1) == 0
const assert (-7 as i8).wrapping_div_euclid(4) == -2 && (-7 as i8).wrapping_rem_euclid(-4) == 1
const assert u8::MAX.cast_signed().wrapping_div(-1).cast_unsigned() == 1 && i8::MIN.wrapping_div(-1).unsigned_abs() == 128
const assert G[0][1].cast_signed() == 98 && P.1.wrapping_pow(3) == 1 && u8::BITS.wrapping_pow(2) == 64

out: u32
total: u32
fn main() {
  out += SUM + P.0[0] as u32 + H.magic[3] as u32 + G[1][1] as u32 + tag(P) as u32
  total += FOLDED.cast_unsigned() as u32 + (7 as u32).wrapping_pow(3) + (200 as u8).cast_signed().unsigned_abs() as u32
}
// run: [0, 0] -> [3533, 401]
"#;

#[test]
fn const_builtins_v12_typed_byte_strings_and_integer_built_ins_run_on_both_engines() {
    let file = Temp::with("const-builtins-v12-typed.rc", TYPED);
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
    assert_eq!(named.out.trim(), "[3533, 401]\nout = 3533\ntotal = 401");
    let both = recant(&["run", path, "--engine", "both", "--round-trip"]);
    assert_eq!(both.code, Exit::Ok, "{both:?}");
    assert_eq!(
        both.out.trim(),
        "mir: [3533, 401]\nroundtrip: ok\nemu: [3533, 401]\nroundtrip: ok\nengines: match"
    );
}

#[test]
fn const_builtins_v12_imports_rewrite_chained_reads() {
    let library = Temp::with(
        "const-builtins-v12-lib.rc",
        "edition \"2027\"\nstruct Arr { arr: [u32; 2], n: u8 }\nconst ROWS: [([u32; 2], u8); 2] = [([1, 2], 3), ([4, 5], 6)]\nconst PS: [Arr; 2] = [Arr { arr: [1, 2], n: 3 }, Arr { arr: [4, 5], n: 6 }]\nconst DEEP: [([[u32; 3]; 2], u8); 1] = [([[1, 2, 3], [4, 5, 6]], 7)]\nconst PAIR = (b\"hi\", 42 as u32)\n",
    );
    let name = library.path().file_name().unwrap().to_str().unwrap();
    let source = format!(
        "edition \"2027\"\nimport \"{name}\" as lib\nconst K = lib::ROWS[0].0[1]\nconst L: [u32; lib::PS[0].arr[1]] = [lib::DEEP[0].0[1][2], lib::ROWS[1].0[0]]\nconst assert K == 2 && L == [6, 4] && lib::ROWS[1].0[1].count_ones() == 2\nconst assert lib::PAIR == (b\"hi\", 42) && lib::PAIR.0.len() == 2 && (lib::PAIR.0, K) == (b\"hi\", 2)\nconst fn pick(i: u32) -> u32 {{\n  let rows = lib::ROWS\n  rows[i].0[1] + lib::PS[i].arr[0]\n}}\nout: u32\nfn main() {{\n  out += lib::ROWS[0].0[1] + lib::PS[1].arr[0] + pick(1) + L[0]\n}}\n// run: [0] -> [21]\n"
    );
    let file = Temp::with("const-builtins-v12-import.rc", &source);
    let path = file.path().to_str().unwrap();
    for args in [vec!["check", path], vec!["test", path, "--opt"]] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{args:?}: {result:?}");
    }
    let run = recant(&["run", path]);
    assert_eq!(run.out.trim(), "[21]", "{run:?}");
}

#[test]
fn const_builtins_v12_reports_invalid_const_diagnostics() {
    for (declaration, message) in [
        (
            "const K = (b\"hi\", 1) < (b\"hi\", 1)",
            "aggregate values support only `==` and `!=`",
        ),
        (
            "const K = (b\"hi\", 1) + (b\"hi\", 1)",
            "aggregate values support only `==` and `!=`",
        ),
        (
            "const fn k(n: u32) -> bool { (b\"hi\", n) >= (b\"hi\", 1) }",
            "aggregate values support only `==` and `!=`",
        ),
        (
            "const K = (b\"hi\", 1).0 < b\"hi\"",
            "byte strings support only `==` and `!=`",
        ),
        (
            "const K = (b\"hi\", 1) == (1, 1)",
            "constant structural type mismatch",
        ),
        (
            "const fn k(n: u32) -> bool { (b\"hi\", n) == (n, 1) }",
            "constant structural type mismatch",
        ),
        (
            "const K = (b\"hi\", 1) == (b\"hi\", 1, 2)",
            "constant structural type mismatch",
        ),
        (
            "const P: (u32, u32) = (b\"hi\", 1)",
            "expected a constant scalar",
        ),
        (
            "const P: ([u8; 3], u32) = (b\"hi\", 1)",
            "constant array length mismatch",
        ),
        (
            "const P: ([u32; 2], u32) = (b\"hi\", 1)",
            "constant structural type mismatch",
        ),
        (
            "const P: ([i8; 2], u32) = (b\"hi\", 1)",
            "constant structural type mismatch",
        ),
        (
            "const G: [[u16; 2]; 2] = [b\"ab\", b\"cd\"]",
            "constant structural type mismatch",
        ),
        (
            "const P: ([u8; 1], u32) = (b\"\", 1)",
            "constant array length mismatch",
        ),
        (
            "struct Hdr { magic: [u8; 4], ver: u8 }\nconst H: Hdr = Hdr { magic: b\"REC\", ver: 1 }",
            "constant array length mismatch",
        ),
        (
            "const fn k(p: ([u8; 3], u32)) -> u8 { p.0[0] }\nconst K = k((b\"hi\", 1))",
            "constant array length mismatch",
        ),
        (
            "const fn k(n: u32) -> ([u16; 2], u32) { (b\"hi\", n) }\nconst K = k(1)",
            "constant structural type mismatch",
        ),
        (
            "const K = (5 as i8).cast_signed()",
            "`.cast_signed()` requires an unsigned u8, u16, u32, or u64 receiver",
        ),
        (
            "const K = (5 as u8).cast_unsigned()",
            "`.cast_unsigned()` requires a signed i8, i16, i32, or i64 receiver",
        ),
        (
            "const K = 5.cast_signed()",
            "`.cast_signed()` requires an unsigned u8, u16, u32, or u64 receiver",
        ),
        (
            "const fn k(flag: bool) -> bool { flag.cast_signed() }",
            "requires an integer receiver, not bool",
        ),
        (
            "const K = 5.wrapping_pow(2)",
            "`.wrapping_pow()` needs a typed integer receiver",
        ),
        (
            "const K = (5 as u8).saturating_pow(-1)",
            "`.saturating_pow(exp)` requires a u32 exponent in 0..=4294967295",
        ),
        (
            "const K = (5 as u8).overflowing_pow(2 as u8)",
            "`.overflowing_pow(exp)` requires a u32 exponent",
        ),
        (
            "const K = (5 as u8).wrapping_div(0)",
            "`.wrapping_div()` with a zero divisor is undefined",
        ),
        (
            "const K = i64::MIN.wrapping_rem(0)",
            "`.wrapping_rem()` with a zero divisor is undefined",
        ),
        (
            "const K = (5 as i16).wrapping_div_euclid(0)",
            "`.wrapping_div_euclid()` with a zero divisor is undefined",
        ),
        (
            "const K = (5 as u32).wrapping_rem_euclid(0)",
            "`.wrapping_rem_euclid()` with a zero divisor is undefined",
        ),
        (
            "const K = (5 as u8).wrapping_div(2 as u16)",
            "type mismatch",
        ),
        (
            "const K = 5.wrapping_div(2)",
            "`.wrapping_div()` needs a typed integer receiver",
        ),
        (
            "const fn k(flag: bool) -> bool { flag.wrapping_rem(flag) }",
            "requires an integer receiver, not bool",
        ),
        ("const K = (b\"hi\", 1).2", "unknown constant field"),
        (
            "const R: [([u32; 2], u8); 1] = [([1, 2], 3)]\nconst K = R[0].0[2]",
            "constant index out of bounds",
        ),
        (
            "const R: [([u32; 2], u8); 1] = [([1, 2], 3)]\nconst K = R[0].2[0]",
            "unknown constant field `2`",
        ),
        (
            "const R: [([u32; 2], u8); 1] = [([1, 2], 3)]\nconst K = R[0].1[0]",
            "constant index",
        ),
        (
            "const fn k(n: u32) -> u32 {\n  let r = [([1, n], 3)]\n  r[0].0[2]\n}",
            "constant index out of bounds",
        ),
    ] {
        let source =
            format!("edition \"2027\"\n{declaration}\nout: u32\nfn main() {{\n  out += 1\n}}\n");
        let file = Temp::with("const-builtins-v12-invalid.rc", &source);
        let result = recant(&["check", file.path().to_str().unwrap()]);
        assert_ne!(result.code, Exit::Ok, "{declaration}: {result:?}");
        let text = format!("{}{}", result.out, result.err);
        assert!(text.contains("R-WF-017"), "{declaration}: {text}");
        assert!(text.contains(message), "{declaration}: {text}");
        assert!(!text.contains("panicked"), "{declaration}: {text}");
    }
}

#[test]
fn const_builtins_v12_keeps_call_targets_and_line_boundaries() {
    for body in [
        "cant ps[0].arr[1].bump()",
        "recant ps[0].arr[1].bump()",
        "cant grid[0][1].bump()",
        "out += ROWS[0].0\n    [1]",
    ] {
        let source = format!(
            "edition \"2027\"\nstruct Cell {{ n: u32 }}\nconst ROWS: [([u32; 2], u8); 1] = [([1, 2], 3)]\nps: [Cell; 2]\ngrid: [[u32; 2]; 2]\nout: u32\nimpl Cell {{ fn bump(&mut self) {{ self.n += 1 }} }}\nfn main() {{\n  {body}\n}}\n"
        );
        let file = Temp::with("const-builtins-v12-syntax.rc", &source);
        let result = recant(&["check", file.path().to_str().unwrap()]);
        assert_ne!(result.code, Exit::Ok, "{body}: {result:?}");
        let text = format!("{}{}", result.out, result.err);
        assert!(text.contains("R-SYN-001"), "{body}: {text}");
        assert!(text.contains("found `[`"), "{body}: {text}");
    }
}
