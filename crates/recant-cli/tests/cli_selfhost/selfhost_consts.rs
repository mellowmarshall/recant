#[cfg(feature = "opt-in")]
use crate::selfhost_emit::{emitted, exec, native};
#[cfg(feature = "opt-in")]
use crate::selfhost_params::{first_diagnostic, marked, refused_at};
#[cfg(feature = "opt-in")]
use crate::support::Temp;
use crate::support::recant;
use recant_cli::exit::Exit;

#[cfg(feature = "opt-in")]
const MODERN: &str = "edition \"2027\"
const N: u32 = 3
const W = 0x1_0000_0000 >> 31
const BIG: u64 = 0xFFFF_FFFF_0000_0001 * 1
const NEG: i64 = -0x1_0000_0005
const SMALL: i8 = -7
const TAB: [u16; 4] = [1, 0xFFFF, 300, 7]
const ROWS: [[u8; 2]; 2] = [[1, 2], [3, 4]]
const REP: [u32; 3] = [N * 2; 3]
const ALIAS = TAB
const PICK = ALIAS[2] + TAB[N]
const EMPTY: u32 = 0
x: u32
w: u64
q: i64
b: i8
h: u16
y
fn main() {
  for i in 0..N { x += i }
  for i in 2..EMPTY { y += 1 }
  w += BIG
  w ^= W << 40
  q -= NEG
  b += SMALL
  h ^= TAB[1]
  y += PICK
  x += REP[2]
}
";

#[cfg(feature = "opt-in")]
const LEGACY: &str = "const K = 0x1_0000_0000 * 3 + 7
const L = K >> 33 == 1
const M = -0x1_0000_0000
const S = (K >>$ 70 == 0) + (M < K) + (0xFFFF_FFFF + 1)
u64 w
u64 v
x
array a[L + 2]
procedure main
  w += K;
  v ^= M;
  x += S;
  for i = L to 2 do a[i] += i rof
";

pub(crate) fn rust_run(path: &str, store: &str, backward: bool) -> String {
    let mut args = vec!["run", path];
    if backward {
        args.push("--backward");
    }
    args.extend(["--store", store, "--fuel", "100000", "--budget", "100000"]);
    let r = recant(&args);
    assert_eq!(r.code, Exit::Ok, "{store}: {r:?}");
    r.out.trim_end().to_owned()
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_c_matches_recant_run_on_typed_and_64_bit_consts_forward_and_backward() {
    for (src, stores) in [
        (
            MODERN,
            [
                "5,1,2,3,4,5,6,7,0,0",
                "0,0,0,0,0,0,0,0,0,0",
                "9,4294967295,7,1,2,250,3,8,0,0",
            ],
        ),
        (
            LEGACY,
            [
                "1,2,3,4,5,0,0,9,8,7",
                "0,0,0,0,0,0,0,0,0,0",
                "4294967295,1,0,7,2,0,0,1,2,3",
            ],
        ),
    ] {
        let file = Temp::with("consts.rc", src);
        let part = emitted(file.path()).expect("stage 1 accepts the program");
        let n = native(&part);
        let path = file.path().to_str().expect("path");
        for store in stores {
            let got = exec(n.bin.path(), &["--store", store]);
            assert_eq!(got, (Some(0), rust_run(path, store, false)), "{store}");
            let end = got.1.trim_matches(['[', ']']).replace(" m [", ",");
            let end = end.replace(']', "").replace(", ", ",");
            let back = exec(n.bin.path(), &["--backward", "--store", &end]);
            assert_eq!(back, (Some(0), rust_run(path, &end, true)), "{end}");
        }
    }
}

#[cfg(feature = "opt-in")]
const E: &str = "edition \"2027\"\n";

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_refuses_const_errors_where_the_rust_compiler_does() {
    let fns = "fn main() {\n  skip\n}\n";
    let use32 = "x: u32\ny\nfn main() {\n";
    let cases = [
        format!("{E}@const K: u8 = 300\n{fns}"),
        format!("{E}  @const K: i8 = -129\n{fns}"),
        format!("{E}const K: i8 = -128\n@const J: i8 = -K\n{fns}"),
        format!("{E}@const K: bool = 2\n{fns}"),
        format!("{E}const K: u8 = 1 @/ 0\n{fns}"),
        format!("{E}const A: u32 = @B + 1\nconst B: u32 = 2\n{fns}"),
        format!("{E}const K = 0x1_0000_0000 >> 32\n{use32}  x += @K\n}}\n"),
        format!("{E}const K: u8 = 3\n{use32}  @x += K\n}}\n"),
        format!("{E}const K: i8 = -3\nconst J = K\n{use32}  @x += J\n}}\n"),
        format!("{E}const K: u64 = 3\na: [u32; @K]\n{fns}"),
        format!("{E}const K: i8 = 3\n{use32}  for i in 1..@K + 1 {{ x += 1 }}\n}}\n"),
        format!("{E}const K: u8 = 3\nconst J: u16 = 3\n{use32}  for i in @K..J {{ x += 1 }}\n}}\n"),
        format!("{E}const K: u8 = 3\n{use32}  for i in 0..K + 1 {{ @x += i }}\n}}\n"),
        format!("{E}const K: u8 = 128\nconst J = 300\n{use32}  for i in K..@J {{ y += 1 }}\n}}\n"),
        format!("@{E}const A: [u8; 3] = [1, 300, 2]\n{fns}"),
        format!("{E}const A: [u8; 3] = @[1, 2]\n{fns}"),
        format!("{E}@const A: [u8; 0] = []\n{fns}"),
        format!("{E}@const A: [u8; 3] = 5\n{fns}"),
        format!("{E}@const A: u8 = [1]\n{fns}"),
        format!("{E}const A: [u8; 3] = [1, 2, 3]\nconst B = @A[3]\n{fns}"),
        format!("{E}const A: [u8; 2] = [1, 2]\nconst B: [u8; 2] = [@[1], 2]\n{fns}"),
        format!("{E}const A: [[u8; 2]; 2] = [[1, 2], @[3]]\n{fns}"),
        format!("{E}const A: [u8; 3] = [1, 2, 3]\nx: u8\nfn main() {{\n  x += A[@3]\n}}\n"),
        format!("{E}const A: [u8; 3] = [1, 2, 3]\n{use32}  @x += A[1]\n}}\n"),
        "const K = 0x1_0000_0000 >> 32\narray a[1 + @K]\nx\nprocedure main\n  skip\n".into(),
        "const K = 0x1_0000_0000\nx\nprocedure main\n  for i = 0 to @K do skip rof\n".into(),
        "const K = 0x1_0000_0000 - 1\nx\nprocedure main\n  x ^= @K\n".into(),
        "const K = 0x1_0000_0000 @/ 2\nx\nprocedure main\n  skip\n".into(),
        "x\n@const K: u32 = 3\nprocedure main\n  skip\n".into(),
        "x\n@const fn f() -> u32 { 1 }\nprocedure main\n  skip\n".into(),
        "@const K = [1, 2]\nx\nprocedure main\n  skip\n".into(),
        "const K = 0xFFFF_FFFF\nx\nprocedure main\n  for i = @K to 1 do skip rof\n".into(),
    ];
    for case in &cases {
        let (src, at) = marked(case);
        assert_eq!(first_diagnostic(&src), Some(at), "check: {src}");
        assert_eq!(refused_at(&src), Some(at), "stage 1: {src}");
    }
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_accepts_the_const_forms_check_accepts() {
    for src in [
        format!("{E}const K: u64 = 0x1_0000_0003 - 0x1_0000_0000\nconst true = 5\nconst T: u32 = true\nfn main() {{\n  skip\n}}\n"),
        format!("{E}const K: u8 = 3\nconst J = 3\nx: u32\nfn main() {{\n  for i in J..K {{ x += 1 }}\n}}\n"),
        format!("{E}const K: bool = true\nconst J: bool = !K\nconst A: [i8; 3] = [-1, 2, 3,]\nfn main() {{\n  skip\n}}\n"),
        format!("{E}const K: u32 = 0\nx: u32\nfn main() {{\n  for i in 4..K {{ x += 1 }}\n}}\n"),
        "const K = 0xFFFF_FFFF + 1\nconst J = 0x1_0000_0000 >> 32\nconst L = J + 1\nx\nprocedure main\n  x += K\n".into(),
    ] {
        let f = Temp::with("accepted.rc", &src);
        let checked = recant(&["check".as_ref(), f.path().as_os_str()]);
        assert_eq!(checked.code, Exit::Ok, "{src}: {checked:?}");
        assert!(emitted(f.path()).is_some(), "{src}");
    }
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_types_for_bounds_with_typed_consts_as_check_does() {
    let cases = [
        ("u8", "0..@K * 256"),
        ("u8", "0..@K + 300"),
        ("u8", "@300 - K..K"),
        ("u16", "0..@K + 70000"),
        ("u16", "0..@65536 - K"),
        ("u8", "K..@K + 256"),
        ("u8", "0..(@K + 1000) - 1000"),
        ("u8", "0..@K - 300 + 300"),
        ("u8", "0..@K + -1"),
        ("u8", "0..@K << 8"),
        ("u8", "0..@K + (1 == 1)"),
        ("u8", "0..K + @-K"),
        ("u16", "0..@~K"),
        ("u32", "0..K + (@K >>$ 1)"),
        ("u8", "0..(@K <$ 1)"),
        ("u8", "300..@K * 256"),
        ("u8", "0..@(K == 3)"),
        ("u32", "0..@!0"),
    ];
    for (ty, bound) in cases {
        let case = format!(
            "{E}const K: {ty} = 3\nn: u32\nfn main() {{\n  for i in {bound} {{ n += 1 }}\n}}\n"
        );
        let (src, at) = marked(&case);
        assert_eq!(first_diagnostic(&src), Some(at), "check: {src}");
        assert_eq!(refused_at(&src), Some(at), "stage 1: {src}");
    }
    for bound in [
        "0..K * 100",
        "0..K + 1 - 1 + 254",
        "0..(K + 1) * (K + 2)",
        "0..K + (300 - 100)",
    ] {
        let src = format!(
            "{E}const K: u8 = 3\nn: u32\nfn main() {{\n  for i in {bound} {{ n += 1 }}\n}}\n"
        );
        let f = Temp::with("accepted.rc", &src);
        let checked = recant(&["check".as_ref(), f.path().as_os_str()]);
        assert_eq!(checked.code, Exit::Ok, "{src}: {checked:?}");
        assert!(emitted(f.path()).is_some(), "{src}");
    }
}
