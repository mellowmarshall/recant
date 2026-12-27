use crate::selfhost_consts::rust_run;
use crate::selfhost_emit::{emitted, exec, native};
use crate::selfhost_params::{first_diagnostic, marked, refused_at};
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const E: &str = "edition \"2027\"\n";
const MAIN: &str = "x: u32\nfn main() {\n  x += 1\n}\n";

const PROGRAM: &str = "edition \"2027\"
type Byte = u8
type Word32 = u32
type Count = Word32
const TABLE: [u32; 4] = [3, 5, 7, 11]
const SHIFT = len(TABLE) * 2
const NEG = -1 as u64
const LOW = 0x1_0000_0005 as u32
const BITS: u32 = (200 as i8) as i32 as u32
const fn mix(a: Byte, b: Byte) -> Word32 {
  let c = (a ^ b) as u32
  assert c < 256
  (c << SHIFT) | len(TABLE)
}
const fn fold(v: u64) -> Byte {
  ((v >> 32) as u32 ^ v as u32) as u8
}
const fn neg(v: i32) -> u64 {
  (-v) as i64 as u64
}
const MIXED: Count = mix(0x0F, 0xF0)
const FOLDED: Byte = fold(0x1234_5678_9ABC_DEF0)
const WIDE: u64 = neg(5) + (~0 as u64 >> 60)
const assert MIXED == 0xFF04 && FOLDED == 0x88, \"packed\"
const assert len(TABLE) == 4 && BITS == 0xFFFF_FFC8
out: Word32
small: Byte
wide: u64
count: Count
grid: [Byte; len(TABLE)]
fn main() {
  out += MIXED + LOW + BITS
  small ^= FOLDED
  wide ^= NEG
  wide += WIDE
  for i in 0..len(TABLE) {
    count += 1
  }
  grid[1] += FOLDED
}
";

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_c_matches_recant_run_on_aliases_casts_and_len_forward_and_backward() {
    let file = Temp::with("casts.rc", PROGRAM);
    let part = emitted(file.path()).expect("stage 1 accepts the program");
    let n = native(&part);
    let path = file.path().to_str().expect("path");
    for store in [
        "0,0,0,0,0,0,0,0,0,0,0",
        "7,1,2,3,9,0,0,1,2,3,4",
        "4294967295,255,4294967295,4294967295,0,0,0,9,9,9,9",
    ] {
        let got = exec(n.bin.path(), &["--store", store]);
        assert_eq!(got, (Some(0), rust_run(path, store, false)), "{store}");
        let end = got.1.trim_matches(['[', ']']).replace(", ", ",");
        let back = exec(n.bin.path(), &["--backward", "--store", &end]);
        assert_eq!(back, (Some(0), rust_run(path, &end, true)), "{end}");
    }
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_refuses_const_word_bounds_and_array_sizes_where_the_rust_compiler_does() {
    let mut cases = Vec::new();
    for bound in [
        "@!0 to 4",
        "0 to @!1",
        "0 to -@!1",
        "0 to ~@!1",
        "1 @<< 2 to 4",
        "0 to 1 @< 2",
        "0 to 2 @&& 1",
        "0 to 4 @/$ 1",
        "0 to 4 @>> 1",
        "@!x to 4",
    ] {
        cases.push(format!(
            "x y\nprocedure main\n  for i = {bound} do y += 1 rof\n"
        ));
    }
    for size in ["1 << 2", "!0", "2 < 3"] {
        cases.push(format!("x y\n@array a[{size}]\nprocedure main\n  y += 1\n"));
        cases.push(format!(
            "x\n@struct S {{ u32 a, array b[{size}] }}\nprocedure main\n  x += 1\n"
        ));
    }
    for decl in [
        "a: [u32; 1 @<< 2]",
        "a: [u32; @!0]",
        "const A: [u32; 2 @< 3] = [1, 2]",
        "struct S { a: [u32; 4 @>> 1] }",
    ] {
        cases.push(format!("{E}{decl}\n{MAIN}"));
    }
    for case in &cases {
        let (src, at) = marked(case);
        assert_eq!(first_diagnostic(&src), Some(at), "check: {src}");
        assert_eq!(refused_at(&src), Some(at), "stage 1: {src}");
    }
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_refuses_len_alias_cast_and_assert_errors_where_the_rust_compiler_does() {
    let a = "const A: [u32; 3] = [1, 2, 3]\nconst N = 3\n";
    let cases = [
        format!("{E}{a}x: u8\nfn main() {{\n  @x += len(A) * 100\n}}\n"),
        format!("{E}{a}x: u32\nfn main() {{\n  x += @len(x)\n}}\n"),
        format!("{E}{a}x: u32\nfn main() {{\n  x += @len(Q)\n}}\n"),
        format!("{E}{a}x: u32\nfn main() {{\n  x += @len(N)\n}}\n"),
        format!("{E}{a}x: u32\nfn main() {{\n  x += @len((A))\n}}\n"),
        format!("{E}{a}x: u32\nfn main() {{\n  x += len(@A[0])\n}}\n"),
        format!("{E}{a}x: u32\nfn main() {{\n  x += @len(A, A)\n}}\n"),
        format!("{E}{a}const fn f(v: u32) -> u32 {{\n  @len(v)\n}}\n{MAIN}"),
        format!("{E}{a}const fn f(v: u32) -> u32 {{\n  let A = 3\n  @len(A)\n}}\n{MAIN}"),
        format!("{E}{a}const K: u64 = len(A) @<< 40\n{MAIN}"),
        format!("{E}type T = u8\nx: T\nfn main() {{\n  @x += 300\n}}\n"),
        format!("{E}type T = @T\n{MAIN}"),
        format!("{E}type T = @U\ntype U = T\n{MAIN}"),
        format!("{E}type T = @Q\n{MAIN}"),
        format!("{E}type T = u8\ntype @T = u16\n{MAIN}"),
        format!("{E}type T = u8\nconst @T = 3\n{MAIN}"),
        format!("{E}struct T {{ a: u32 }}\ntype @T = u8\n{MAIN}"),
        format!("{E}type T = u8\n@T: u8\n{MAIN}"),
        format!("{E}type T = u8\nx: u32\nfn @T() {{\n  x += 1\n}}\nfn main() {{\n  x += 1\n}}\n"),
        format!(
            "{E}type T = u8\nx: u8\nfn f(@T: &u8) {{\n  x += 1\n}}\nfn main() {{\n  x += 1\n}}\n"
        ),
        format!("{E}type A = B\ntype B = @C\ntype C = B\n{MAIN}"),
        format!("{E}const K = 1 / 0\ntype T = @Q\n{MAIN}"),
        format!("{E}type T = \nx@: u32\nfn main() {{\n  x += 1\n}}\n"),
        format!("{E}type T = u8 @x: u32\nfn main() {{\n  x += 1\n}}\n"),
        format!("{E}type @= u8\n{MAIN}"),
        format!("{E}type@: u32\nfn main() {{\n  type += 1\n}}\n"),
        format!("{E}@const K: u8 = 255 as u8 + 1\n{MAIN}"),
        format!("{E}const K = @-(3 as u8) as u32\n{MAIN}"),
        format!("{E}const K = 3 as @Q\n{MAIN}"),
        format!("{E}const fn f(a: u32) -> u16 {{\n  @a as u8\n}}\n{MAIN}"),
        format!("{E}@const assert 1 == 2, \"no\"\n{MAIN}"),
        format!("{E}@const assert 0\n{MAIN}"),
        format!("{E}const assert 1 @/ 0 == 1\n{MAIN}"),
        format!("{E}@const assert K == 5\nconst K = 4\n{MAIN}"),
        format!("{E}const K: u8 = 3\n@const assert K\n{MAIN}"),
        format!("{E}const assert 1 == 1, @5\n{MAIN}"),
        format!(
            "{E}const fn f(a: u32) -> u32 {{\n  @assert a == 4\n  a\n}}\nconst K = f(3)\n{MAIN}"
        ),
        format!("{E}const fn f(a: u32) -> u32 {{\n  @assert a\n  a\n}}\nconst K = f(3)\n{MAIN}"),
        format!("{E}const fn f(a: u32) -> u32 {{\n  assert a == 3,\n  @a\n}}\n{MAIN}"),
        "x\n@const assert 1 == 1\nprocedure main\n  x += 1\n".to_owned(),
        "x\nconst K = 3 as @u8\nprocedure main\n  x += 1\n".to_owned(),
    ];
    let mut bad = Vec::new();
    for case in &cases {
        let (src, at) = marked(case);
        let (c, s) = (first_diagnostic(&src), refused_at(&src));
        if c != Some(at) || s != Some(at) {
            bad.push(format!("{src:?} marker {at} check {c:?} stage1 {s:?}"));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_accepts_the_len_alias_cast_and_assert_forms_check_accepts() {
    let a = "const A: [u32; 3] = [1, 2, 3]\narray g[5]\n";
    for body in [
        format!("{a}x: u32\nfn main() {{\n  x += len(A) * len(g) - 2\n}}\n"),
        format!("{a}const fn f() -> u32 {{\n  len(A) + len(g)\n}}\nconst K = f()\n{MAIN}"),
        format!("{a}const K: [u8; len(A)] = [1, 2, 3]\n{MAIN}"),
        format!("{a}x: u32\nfn main() {{\n  for i in len(A)..len(g) {{ x += 1 }}\n}}\n"),
        "type T = U\ntype U = u16\nx: T\nfn main() {\n  x += 1\n}\n".to_owned(),
        "x: T\ntype T = u64\nfn main() {\n  x += 1\n}\n".to_owned(),
        "struct P { a: u32 }\ntype T = P\nx: T\nfn main() {\n  x.a += 1\n}\n".to_owned(),
        "type T = u8\nconst fn f(a: T) -> T {\n  a + 1\n}\nx: u8\nfn main() {\n  x += f(3)\n}\n"
            .to_owned(),
        "type T = u8; x: T\nfn main() {\n  x += 1\n}\n".to_owned(),
        format!("const K: u16 = 300 as u8\n{MAIN}"),
        format!("const K = 300 as u8 + 1\n{MAIN}"),
        format!("const K = (0xFFFF_FFFF + 1) as u64\n{MAIN}"),
        format!("const K = 65535 as i16 as i32 as u32\n{MAIN}"),
        format!("const K = (2 < 3) as u8 + 7 as bool as u8\n{MAIN}"),
        format!(
            "const fn g(a: u32) -> u64 {{\n  (a as u64) * (a as u64) % 7 as u64\n}}\nconst K = g(0xFFFF_FFFF)\n{MAIN}"
        ),
        format!("const assert 3\nconst assert -1\nconst assert 0x1_0000_0000\n{MAIN}"),
        format!(
            "const fn f(a: u32) -> u32 {{\n  a * 2\n}}\nconst assert f(2) == 4 && f(3) == 6\n{MAIN}"
        ),
        format!(
            "const fn f(a: u32) -> u32 {{\n  let b = a\n  assert b > 2, \"small\"\n  b\n}}\nconst K = f(3)\n{MAIN}"
        ),
    ] {
        let src = format!("{E}{body}");
        let f = Temp::with("accepted.rc", &src);
        let checked = recant(&["check".as_ref(), f.path().as_os_str()]);
        assert_eq!(checked.code, Exit::Ok, "{src}: {checked:?}");
        assert!(emitted(f.path()).is_some(), "{src}");
    }
}
