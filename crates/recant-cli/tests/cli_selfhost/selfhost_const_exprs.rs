use crate::cgen_helpers::width;
use crate::selfhost::root;
use crate::selfhost_budget::refused_at_hash;
use crate::selfhost_cgen::{accept_all, refuse_all};
use crate::selfhost_consts::rust_run;
use crate::selfhost_emit::{emitted, exec, native};
use crate::selfhost_params::refused_at;
use crate::support::{Temp, csv, recant};
use recant_cli::exit::Exit;

fn mir_nvars(path: &std::path::Path) -> usize {
    let r = recant(&["mir".as_ref(), path.as_os_str()]);
    assert_eq!(r.code, Exit::Ok, "{}", r.err);
    let first = r.out.lines().next().expect("vars line");
    assert!(first.starts_with("vars "), "{first}");
    first.split_whitespace().count() - 1
}

fn c_nvars(c: &str) -> usize {
    let line = c
        .lines()
        .find(|l| l.starts_with("#define RC_NVARS "))
        .expect("RC_NVARS");
    line.strip_prefix("#define RC_NVARS ((size_t)")
        .expect("RC_NVARS format")
        .strip_suffix(')')
        .expect("RC_NVARS end")
        .parse()
        .expect("nvars usize")
}

fn run_parity(src: &str, mem: usize, stores: &[(&[u32], &[u32])]) {
    let f = Temp::with("const_exprs.rc", src);
    let chk = recant(&["check".as_ref(), f.path().as_os_str()]);
    assert_eq!(chk.code, Exit::Ok, "{src}\n{}", chk.err);
    let want_nvars = mir_nvars(f.path());
    let part = emitted(f.path()).unwrap_or_else(|| panic!("stage 1 refused:\n{src}"));
    assert_eq!(c_nvars(&part), want_nvars, "RC_NVARS mismatch:\n{src}");
    assert_eq!(width(&part), want_nvars + mem, "memory mismatch:\n{src}");
    let n = native(&part);
    let path = f.path().to_str().expect("path");
    for (vars, words) in stores {
        let mut s = vars.to_vec();
        s.resize(want_nvars, 0);
        s.extend_from_slice(words);
        s.resize(want_nvars + mem, 0);
        let c = csv(&s);
        let got = exec(n.bin.path(), &["--store", &c]);
        let want = rust_run(path, &c, false);
        assert_eq!(got, (Some(0), want.clone()), "{src}\nstore={c}");
        let end = want.replace("] m [", ",").replace(['[', ']', ' '], "");
        let back = exec(n.bin.path(), &["--backward", "--store", &end]);
        let want_back = rust_run(path, &end, true);
        assert_eq!(back, (Some(0), want_back), "{src}\nend={end}");
    }
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_matches_recant_run_on_spec_const_exprs_forward_and_backward() {
    let file = root().join("spec/lang/ed2027/const_exprs.rc");
    let src = std::fs::read_to_string(&file).expect("read const_exprs.rc");
    run_parity(
        &src,
        12,
        &[
            (&[5], &[3, 7, 8, 14]),
            (&[0], &[14, 8, 7, 3]),
            (&[u32::MAX], &[1, 2, 3, 4]),
        ],
    );
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_accepts_const_expr_operators_aliases_generics_and_budgets() {
    let ops = r#"edition "2027"
const A = 2
const B = A * 3
const C = (B + 2) >> 1
const D = (C | 1) ^ 3
const E = (D & 7) + (9 % 4)
struct Point { x: u32 }
type P = Point
type Seg = [P; A + 1]
type Buf = [u32; B - A]
buf: Buf
pts: Seg
out: u32
#[budget(data <= N * 2 + 1)]
fn bump<const N: u32, const M: u32>(o: &mut u32) {
  for i in 0..N {
    o += M
  }
}
fn take_seg<const L: u32>(p: &mut [Point; L]) {
  p[0].x += E
  p[L - 1].x ^= A
}
fn take_buf<const W: u32>(b: &[u32; W], o: &mut u32) {
  o ^= b[W - 1]
}
fn main() {
  cant bump::<C, (1 << A)>(&mut out)
  recant bump::<A, (A + 1)>(&mut out)
  cant take_seg(&mut pts)
  cant take_buf(&buf, &mut out)
}
"#;
    run_parity(
        ops,
        7,
        &[(&[0], &[1, 2, 3, 4, 10, 20, 30]), (&[u32::MAX], &[])],
    );

    let nested = r#"edition "2027"
const W = 2
struct Point { x: u32 }
struct Seg { a: Point, b: Point }
segs: [Seg; W]
out: u32
fn step<const N: u32>(s: &mut [Seg; N]) {
  for i in 0..N {
    s[i].a.x += N
    s[i].b.x ^= 5
  }
}
fn main() {
  cant step(&mut segs)
  out += 1
}
"#;
    run_parity(nested, 4, &[(&[0], &[1, 2, 3, 4]), (&[7], &[u32::MAX; 4])]);

    let multi_bud = r#"edition "2027"
const T = 2
out: u32
fn add<const N: u32>(o: &mut u32) {
  o += N
}
#[budget(data <= (N << 1) + 1)]
fn loop_n<const N: u32>(o: &mut u32) {
  for i in 0..N {
    o += 1
  }
}
fn main() {
  cant add::<(T)>(&mut out)
  cant add::<T + 1>(&mut out)
  cant loop_n::<4>(&mut out)
  cant loop_n::<2>(&mut out)
}
"#;
    run_parity(multi_bud, 0, &[(&[0], &[]), (&[7], &[])]);
    let inferred = r#"edition "2027"
const L = 2 + 2
g: [u32; L]
out: u32
fn last<const N: u32>(a: &[u32; N], o: &mut u32) {
  o ^= a[N - 1]
  o += N
}
fn main() {
  cant last(&g, &mut out)
}
"#;
    run_parity(inferred, 4, &[(&[3], &[1, 2, 3, 4])]);
    accept_all(&[
        r#"edition "2027"
const W = 4
out: u32
#[budget(data <= W * 2)]
fn f() {
  out += 1
}
fn main() {
  cant f()
}
"#
        .to_string(),
        r#"edition "2027"
out: u32
fn add<const N: u32>(o: &mut u32) {
  o += N
}
fn main() {
  cant add::<(1 << 3)>(&mut out)
}
"#
        .to_string(),
        budget("const A = 4294967295\n", "data <= A"),
    ]);
}

const E: &str = "edition \"2027\"\n";
const POINT: &str = "struct Point { x: u32 }\n";
const HAS_ARRAY: &str = "struct HasArr { a: [u32; 2] }\n";
const SKIP: &str = "fn main() { skip }\n";

fn generic(consts: &str, arg: &str) -> String {
    format!(
        "{E}{consts}out: u32\nfn add<const N: u32>(o: &mut u32) {{ o += N }}\nfn main() {{ cant add::<{arg}>(&mut out) }}\n"
    )
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_folds_generic_arguments_to_the_values_recant_run_uses() {
    let args = [
        "1 + 2 * 3",
        "5 ^ 1 | 8 & 12",
        "(1 << 33)",
        "(1 << 3 + 1)",
        "0 - 1",
        "65536 * 65536",
        "10 - 3 - 2",
        "100 / 10 / 2",
        "(~5 & 255)",
        "(-1)",
        "(-(3) + 5)",
        "(!3)",
        "(0 - 1) / 2",
        "(4294967295 + 3) / 2",
        "(!0)",
        "MASK",
        "(3 && 0)",
        "((0 - 1) <$ 1)",
        "(1 < 2 && 2 < 3)",
        "(1 < 2 || 3 < 2)",
        "((1 < 2) < 3)",
        "(0x80000000 >>$ 4)",
        "SHIFT",
        "BYTE",
        "CHAIN * 2",
    ];
    let calls: String = args
        .iter()
        .map(|a| format!("  mix ^= out\n  out += mix << 5\n  cant add::<{a}>(&mut out)\n"))
        .collect();
    let src = format!(
        "{E}const SHIFT = 1 << 33\nconst LATE = SHIFT + 1\nconst MASK = ~LATE\nconst BYTE: u8 = 200\nconst CHAIN = (LATE + 2) >> 1\nout: u32\nmix: u32\nfn add<const N: u32>(o: &mut u32) {{ o += N }}\nfn main() {{\n{calls}}}\n"
    );
    run_parity(&src, 0, &[(&[0, 0], &[]), (&[9, 4], &[])]);
}

const RECORDS: &str =
    "struct Q { v: u32, w: u8 }\nstruct Point { x: u32, q: Q }\ng: [Point; 4]\nout: u32\n";

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_refuses_writes_through_a_shared_record_array_where_check_does() {
    let bodies = [
        "@p[0].x += 1",
        "@p[0].x -= 1",
        "@p[0].x ^= 1",
        "@p[1].q.v += 1",
        "@p[1].q.w ^= 1",
        "for i in 0..4 { @p[i].x += 3 }",
        "if out == 0 { @p[0].x += 1 }",
        "@p[0].x rotl= 3",
        "@p[0].x += out",
        "@p[0].x <=> out",
        "@p[4].x += 1",
        "with { out += 1 } do { @p[0].x += 1 }",
    ];
    let calls = [
        ("fn f(p: &[Point; 4])", "cant f(&g)"),
        ("fn f(p: &[Point; 4])", "skip"),
        ("type T = [Point; 4]\nfn f(p: &T)", "cant f(&g)"),
        ("type T = [Point; 4]\nfn f(p: &T)", "skip"),
        ("fn f<const N: u32>(p: &[Point; N])", "cant f(&g)"),
    ];
    let mut cases = Vec::new();
    for (head, main) in calls {
        for body in bodies {
            cases.push(format!(
                "{E}{RECORDS}{head} {{ {body} }}\nfn main() {{ {main} }}\n"
            ));
        }
    }
    cases.push(format!(
        "{E}struct R {{ a: [u32; 4] }}\nr: R\nfn f(p: &R) {{ @p.a[0] += 1 }}\nfn main() {{ cant f(&r) }}\n"
    ));
    refuse_all(&cases);
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_writes_through_a_mutable_record_array_as_recant_run_does() {
    let src = format!(
        "{E}{RECORDS}fn f(p: &mut [Point; 4]) {{
  if out == 0 {{ p[0].x += 1 }}
  p[0].x -= 7
  p[1].q.v += 1
  p[1].q.w ^= 1
  for i in 0..4 {{ p[i].x += 3 }}
  p[0].x rotl= 3
  p[2].x += out
  p[0].x <=> out
}}
fn main() {{ cant f(&mut g) }}
"
    );
    run_parity(
        &src,
        12,
        &[(&[0], &[1, 2, 3, 4, 5, 6, 7, 8]), (&[9], &[u32::MAX; 8])],
    );
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_refuses_chained_comparisons_at_the_second_operator() {
    let ops = ["==", "!=", "<", "<=", ">", ">=", "<$", "<=$", ">$", ">=$"];
    let mut cases = Vec::new();
    for a in ops {
        for b in ops {
            cases.push(generic("", &format!("(5 {a} 3 @{b} 1)")));
        }
    }
    cases.push(generic("", "(1 < 2 + 3 @< 1)"));
    cases.push(generic("", "(!(1) == 0 @== 0)"));
    refuse_all(&cases);
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_refuses_bad_record_array_lengths_and_elements_where_check_does() {
    let mut cases: Vec<String> = [
        "pts: [@Point; 0]",
        "pts: [@Point; 1 / 0]",
        "const W = 4\npts: [@Point; W - W]",
        "const W = 0\npts: [@Point; 4 / W]",
        "pts: [@Point; Q]",
        "pts: [@Missing; 2]",
        "fn f(p: &mut [@Point; 0]) { skip }",
        "fn f(p: &mut [@Point; 1 / 0]) { skip }",
        "fn f(p: &[Point@]) { skip }",
    ]
    .iter()
    .map(|d| format!("{E}{POINT}{d}\n{SKIP}"))
    .collect();
    cases.extend(
        [
            "x: [@HasArr; 2]",
            "fn f(x: &mut [@HasArr; 2]) { skip }",
            "struct Outer { h: HasArr }\nx: [@Outer; 2]",
        ]
        .iter()
        .map(|d| format!("{E}{HAS_ARRAY}{d}\n{SKIP}")),
    );
    refuse_all(&cases);
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_refuses_bad_array_aliases_where_check_does_even_when_unused() {
    let cases: Vec<String> = [
        "type T = [u32; 1 @/ 0]",
        "type T = [u32; 1 @/ 0]\nx: T",
        "type T = [Point; 1 @/ 0]",
        "type T = [Point; 1 @/ 0]\npts: T",
        "type T = [u32; @0]",
        "type T = [Point; @0]\npts: T",
        "type T = [u32; @Q]",
        "const W = 4\ntype T = [Point; @W - W]\npts: T",
        "const W: u64 = 4\ntype T = [u32; @W]",
        "type T = [@Missing; 2]",
        "type C = @[C; 2]",
        "type A = @[B; 2]\ntype B = A",
        "type A = @B\ntype B = [A; 2]",
        "type A = @[B; 2]\ntype B = [A; 2]",
        "arr: [u32; 1 @<< 2]",
        "const A = 7 @/ 0\ntype T = [u32; A]",
        "const A = @A\ntype T = [u32; A + 1]",
        "type T = [u32; (1 < 2 @< 3)]",
        "type T = [Point; (1 == 1 @== 1)]\npts: T",
        "const A = 4294967296 - 1\ntype T = [Point; @A]\npts: T",
        "const B: u64 = 9\nconst A = B\ntype T = [Point; @A]\npts: T",
        "const B: i64 = 9\nconst A = B\ntype T = [Point; @A]\npts: T",
        "type T = [Point; @A]\npts: T\nconst A = 4294967296 - 1",
        "const A = 4294967296 - 1\ntype T = [Point; @A]\nfn f(p: &mut T) { skip }",
        "const A = 4294967296 - 1\ntype T = [Point; 1 + @A]\npts: T",
        "type S = Point\nconst A = 4294967296 - 1\ntype T = [S; @A]\npts: T",
        "const B: u8 = 2\nconst A = B - 2\ntype T = [Point; @A]\npts: T",
        "const A = 4294967296 - 1\npts: [@Point; 1 / 0]\ntype T = [Point; A]",
        "const A = 4294967296 - 1\ntype T = [Point; @A]\npts: [Point; 1 / 0]",
        "const A = 4294967296 - 1\ntype T = [Point; @A]\npts: T\nfn f(p: &mut [Point; 0]) { skip }",
        "const B = 7 @/ 0\nconst A = 4294967296 - 1\ntype T = [Point; A]\npts: T",
        "const A = 7 @/ 0\ntype T = [Point; A]\npts: T",
    ]
    .iter()
    .map(|d| format!("{E}{POINT}{d}\n{SKIP}"))
    .collect();
    refuse_all(&cases);
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_refuses_bad_generic_arguments_at_the_operator_check_names() {
    refuse_all(&[
        generic("", "1 @/ 0"),
        generic("", "1 @% 0"),
        generic("", "(1 @/ 0)"),
        generic("", "(2 + (1 @/ 0)) * 3"),
        generic("", "1 @/ (2 - 2)"),
        generic("", "1 @<< 2"),
        generic("", "1 +@"),
        generic("", "1 @2"),
        generic("const W = 0\n", "4 @/ W"),
        generic("const A = @B\nconst B = A\n", "A"),
    ]);
}

fn budget(consts: &str, limit: &str) -> String {
    format!(
        "{E}{consts}out: u32\n#[budget({limit})]\nfn f() {{ out += 1 }}\nfn main() {{ cant f() }}\n"
    )
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_refuses_bad_const_expr_budgets_at_their_attribute() {
    refused_at_hash(
        &[
            budget("", "data <= 1 / 0"),
            budget("", "erased_bits <= 1 / 0"),
            budget("const W: u64 = 3\n", "data <= W * 1"),
            budget("const W: u8 = 255\n", "data <= W + 1"),
            budget("const W: u8 = 255\nconst V = W\n", "data <= V + 1"),
            budget("const W = 256 as u8\n", "data <= W * 1"),
            budget("", "data <= 1 << 2"),
            budget("", "data <= 2 - 2"),
            budget("", "data <= (1 == 1 == 1)"),
            budget("", "erased_bits <= (1 < 2 < 3)"),
            budget("const A = 4294967296 - 1\n", "data <= A"),
            budget("const A = 4294967296 - 1\n", "erased_bits <= A"),
            budget("const A = 4294967296\n", "erased_bits <= A"),
            budget(
                "const B = 4294967296\nconst A = B - 4294967290\n",
                "data <= A",
            ),
            budget("const A = 5 as u64\n", "data <= A"),
            format!(
                "{E}out: u32\n#[budget(data <= N)]\nfn f<const N: u32>() {{ out += 1 }}\nfn main() {{\n  cant f::<2>()\n  cant f::<0>()\n}}\n"
            ),
        ],
        Exit::Diagnostics,
    );
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_refuses_valid_const_forms_it_cannot_evaluate_yet() {
    let array = "const A: [u32; 2] = [7, 9]\n";
    let point_alias = "const W = 260 as u8\nstruct Point { x: u32 }\ntype T = [Point; W]\nx: T\n";
    let cases = [
        generic("const W = 300 as u8\n", "W"),
        generic("const W = 300 as u8\n", "W + 1"),
        generic("const fn k(a: u32) -> u32 { a }\nconst W = k(3)\n", "W"),
        generic(&format!("{array}const W = A[1]\n"), "W"),
        generic(&format!("{array}const W = A.len()\n"), "W"),
        generic("const W = 5.min(3)\n", "W"),
        generic("const W = 1 < 2\n", "W"),
        generic("const W: u8 = 2 + 1\n", "W"),
        generic("const W: u8 = 255\n", "W + 1"),
        generic("const W: u16 = 65535\n", "(W << 4)"),
        generic("const W: u8 = 255\nconst V = W\n", "V + 1"),
        generic("", "(1 as u32)"),
        format!("{E}{point_alias}fn main() {{ x[1].x += 1 }}\n"),
    ];
    for src in &cases {
        let f = Temp::with("limit.rc", src);
        let checked = recant(&["check".as_ref(), f.path().as_os_str()]);
        assert_eq!(checked.code, Exit::Ok, "{src}: {checked:?}");
        assert!(refused_at(src).is_some(), "accepted {src}");
    }
}
