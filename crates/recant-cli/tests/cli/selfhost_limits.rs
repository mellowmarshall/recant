use crate::selfhost_emit::emitted;
use crate::selfhost_params::{first_diagnostic, marked, refused_at};
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const H: &str = "x\nk\nu64 w\nu8 b\narray a[4]\n";

fn chain(leaf: &str, n: usize) -> String {
    vec![leaf; n].join(" + ")
}

fn marked_chain(leaf: &str) -> String {
    format!("{} @+ {leaf}", chain(leaf, 1000))
}

#[test]
fn stage1_refuses_operator_chains_past_1000_where_the_rust_compiler_does() {
    let m = format!("{H}procedure main\n");
    let (k, one) = (marked_chain("k"), marked_chain("1"));
    let k999 = chain("k", 999);
    let k998 = chain("k", 998);
    let cases = [
        format!("{m}  x += {k}\n"),
        format!("{m}  x += {one}\n"),
        format!("{m}  w += {}\n", marked_chain("0x100000000")),
        format!("{H}const N = {one}\nprocedure main\n  skip\n"),
        format!("{m}  a[{k}] += 1\n"),
        format!("{m}  x ^= a[{k}]\n"),
        format!("{m}  if {k} then skip fi 0\n"),
        format!("{m}  local t = {k} do skip delocal t = 0\n"),
        format!(
            "{m}  for i = 0 to {} do skip rof\n",
            marked_chain("1").replace(" + ", " * ").replace("@+", "@*")
        ),
        format!("{m}  x += {k999} @<= 1\n"),
        format!("{m}  x += {k999} @<$ 1\n"),
        format!("{m}  x += {k998} @<=$ 1\n"),
        format!("{m}  x += {k998} @&& 1\n"),
        format!("{m}  x += ({k998}) @>>$ 1\n"),
        format!("{m}  x += 1 @<=$ ({k998})\n"),
        format!("{m}  b += 300;\n  x += {k}\n"),
        format!("{m}  x += {k};\n  b += 300\n"),
    ];
    for case in &cases {
        let (src, at) = marked(case);
        assert_eq!(first_diagnostic(&src), Some(at), "{src}");
        assert_eq!(refused_at(&src), Some(at), "{src}");
    }
    let k1000 = chain("k", 1000);
    for src in [
        format!("{m}  x += {k1000}\n"),
        format!("{m}  x += {k999} > 1\n"),
        format!("{m}  x += {k999} == 1\n"),
        format!("{m}  x += ({k998}) >>$ k\n"),
        format!(
            "{H}const N = {}\nprocedure main\n  skip\n",
            chain("1", 1000)
        ),
    ] {
        let f = Temp::with("accepted.rc", &src);
        assert_eq!(
            recant(&["check".as_ref(), f.path().as_os_str()]).code,
            Exit::Ok,
            "{src}"
        );
        assert!(emitted(f.path()).is_some(), "{src}");
    }
}

#[test]
fn stage1_reports_a_bad_literal_before_type_errors_as_the_lexer_runs_first() {
    let m = format!("{H}procedure main\n");
    let mut cases = Vec::new();
    for lit in [
        "99999999999999999999",
        "0x",
        "1__0",
        "12_",
        "0b12",
        "12abc",
        "1u8",
    ] {
        cases.push(format!("{m}  b += 300;\n  x += @{lit}\n"));
        cases.push(format!("{m}  y += 1;\n  x += @{lit}\n"));
        cases.push(format!("{m}  x += {};\n  x += @{lit}\n", chain("1", 1001)));
        cases.push(format!("{m}  x += @{lit};\n  x += (1\n"));
        cases.push(format!("{m}  x += (1@;\n  x += {lit}\n"));
        cases.push(format!("{m}  b += 300\nprocedure p\n  x += @{lit}\n"));
        cases.push(format!("const N = @{lit}\n{m}  skip\n"));
    }
    cases.push(format!("{m}  x += @0x;\n  x += 12_\n"));
    cases.push(format!("{m}  x += @$;\n  x += 0x\n"));
    for case in &cases {
        let (src, at) = marked(case);
        assert_eq!(first_diagnostic(&src), Some(at), "{src}");
        assert_eq!(refused_at(&src), Some(at), "{src}");
    }
}

fn assert_too_deep(src: &str) {
    let f = Temp::with("deep.rc", src);
    let r = recant(&["check".as_ref(), f.path().as_os_str()]);
    assert_eq!(r.code, Exit::Diagnostics, "{src}: {r:?}");
    assert!(r.err.contains("R-SYN-002"), "{src}: {}", r.err);
    assert!(emitted(f.path()).is_none(), "wrongly accepted: {src}");
}

fn assert_depth_ok(src: &str) {
    let f = Temp::with("depth_ok.rc", src);
    let r = recant(&["check".as_ref(), f.path().as_os_str()]);
    assert_eq!(r.code, Exit::Ok, "{src}: {r:?}");
    assert!(emitted(f.path()).is_some(), "wrongly refused: {src}");
}

#[test]
fn stage1_refuses_deep_nesting_past_1000_where_the_rust_compiler_does() {
    let e = "edition \"2027\"\n";
    let parens = |n: usize, atom: &str| format!("{}{atom}{}", "(".repeat(n), ")".repeat(n));
    let nest = |n: usize, open: &str, body: &str, close: &str| {
        format!("{}{body}{}", open.repeat(n), close.repeat(n))
    };
    let locals = |n: usize, modern: bool| {
        let mut pre = String::new();
        let mut post = String::new();
        for k in 0..n {
            if modern {
                pre += &format!("local t{k}: u32 = 0 {{ ");
                post = format!(" }} delocal t{k} = 0{post}");
            } else {
                pre += &format!("local t{k} = 0 do ");
                post = format!(" delocal t{k} = 0{post}");
            }
        }
        format!("{pre}skip{post}")
    };
    let calls = |n: usize| format!("{}1{}", "id(".repeat(n), ")".repeat(n));
    let lanes = |n: usize| format!("{}1{}", "udiv64.lo(".repeat(n), ", 0, 1, 0)".repeat(n));
    let refused = [
        format!("x\nprocedure main\n  x += {}\n", parens(90, "1")),
        format!(
            "x\nprocedure main\n  if {} then skip fi 0\n",
            parens(90, "1")
        ),
        format!("const N = {}\nx\nprocedure main\n  skip\n", parens(90, "1")),
        format!(
            "x\nprocedure main\n  for i = {} to 1 do skip rof\n",
            parens(90, "0")
        ),
        format!(
            "struct S {{ array a[{}] }}\nx\nprocedure main\n  skip\n",
            parens(90, "1")
        ),
        format!(
            "x\nprocedure main\n  requires {} == 0\n  x += 1\n",
            parens(90, "x")
        ),
        format!(
            "x\nprocedure main\n  from x == 0 invariant {} == 0 do x += 1 until x == 1\n",
            parens(89, "x")
        ),
        format!(
            "x\nprocedure main\n  x += udiv64.lo({}, 0, 1, 0)\n",
            parens(89, "1")
        ),
        format!("x\nprocedure main\n  x += {}1\n", "!".repeat(984)),
        format!("x\nprocedure main\n  x += {}1\n", "~".repeat(984)),
        format!("x\nprocedure main\n  x += {}1\n", "-".repeat(984)),
        format!("x\nprocedure main\n  x += ({}1)\n", "!".repeat(973)),
        format!(
            "x\nprocedure main\n  x += {}\n",
            parens(10, &format!("{}1", "!".repeat(874)))
        ),
        format!(
            "x\nprocedure main\n  {}\n",
            nest(329, "if 1 then ", "skip", " fi 1")
        ),
        format!(
            "x\nprocedure main\n  {}\n",
            nest(329, "from 1 do ", "skip", " until 1")
        ),
        format!(
            "x\nprocedure main\n  {}\n",
            nest(332, "with skip do ", "skip", " end")
        ),
        format!("x\nprocedure main\n  {}\n", locals(329, false)),
        format!("x\nprocedure main\n  x += {}\n", lanes(82)),
        format!(
            "x\nprocedure main\n  {}\n",
            nest(
                10,
                "if 1 then ",
                &format!("x += {}1", "!".repeat(954)),
                " fi 1"
            )
        ),
        format!(
            "x\nprocedure main\n  if 1 then for i = 0 to 0 do x += {}1 rof fi 1\n",
            "!".repeat(978)
        ),
        format!(
            "x\narray a[4]\nprocedure main\n  requires {} == 0\n  x += 1\n",
            nest(10, "a[", &format!("{}0", "!".repeat(854)), "]")
        ),
        format!(
            "x\nprocedure main\n  for i = ({}0) to 1 do skip rof\n",
            "!".repeat(977)
        ),
        format!("{e}x: u32\nfn main() {{\n  x += {}\n}}\n", parens(76, "1")),
        format!(
            "{e}const N = {}\nx: u32\nfn main() {{ skip }}\n",
            parens(76, "1")
        ),
        format!("{e}x: u32\nfn main() {{\n  x += {}1\n}}\n", "~".repeat(981)),
        format!(
            "{e}const N = {}1\nx: u32\nfn main() {{ skip }}\n",
            "~".repeat(982)
        ),
        format!(
            "{e}x: u32\nfn main() {{\n  {}\n}}\n",
            nest(246, "if 1 { ", "skip", " } fi 1")
        ),
        format!(
            "{e}x: u32\nfn main() {{\n  if 0 {{ skip }}{}\n}}\n",
            " else if 0 { skip }".repeat(980)
        ),
        format!(
            "{e}x: u32\nfn main() {{\n  {}\n}}\n",
            nest(10, "if 1 { ", &format!("x += {}1", "~".repeat(941)), " }")
        ),
        format!(
            "{e}x: u32\nfn main() {{\n  if 0 {{ skip }}{} else {{ x += {}1 }}\n}}\n",
            " else if 0 { skip }".repeat(10),
            "~".repeat(967)
        ),
        format!(
            "{e}x: u32\nfn main() {{\n  {}\n}}\n",
            nest(
                10,
                "from 1 { ",
                &format!("x += {}1", "~".repeat(951)),
                " } until 1"
            )
        ),
        format!(
            "{e}a: [u32; 4]\nfn main() {{\n  a[{}0] += 1\n}}\n",
            "~".repeat(980)
        ),
        format!(
            "{e}x: u32\nfn main() {{\n  if ({}1) {{ skip }}\n}}\n",
            "~".repeat(967)
        ),
        format!(
            "{e}const fn f() -> u32 {{ return {} }}\nx: u32\nfn main() {{ skip }}\n",
            parens(76, "1")
        ),
        format!(
            "{e}const fn f() -> u32 {{ let a = {}; a }}\nx: u32\nfn main() {{ skip }}\n",
            parens(76, "1")
        ),
        format!(
            "{e}const fn f() -> u32 {{ {}1 }}\nx: u32\nfn main() {{ skip }}\n",
            "~".repeat(981)
        ),
        format!(
            "{e}const fn f() -> u32 {{ let mut a: u32 = 0; {}; a }}\nx: u32\nfn main() {{ skip }}\n",
            nest(327, "if true { ", "a += 1", " }")
        ),
        format!(
            "{e}const fn f() -> u32 {{ let mut a: u32 = 0; {}; a }}\nx: u32\nfn main() {{ skip }}\n",
            nest(327, "while false { ", "a += 1", " }")
        ),
        format!(
            "{e}const fn f() -> u32 {{ let mut a: u32 = 0; if false {{ a += 1 }}{}; a }}\nx: u32\nfn main() {{ skip }}\n",
            " else if false { a += 1 }".repeat(977)
        ),
        format!(
            "{e}const fn f() -> u32 {{ let mut a: u32 = 0; {}; a }}\nx: u32\nfn main() {{ skip }}\n",
            nest(
                10,
                "if true { ",
                &format!("a += {}1", "~".repeat(950)),
                " }"
            )
        ),
        format!(
            "{e}const fn f() -> u32 {{ let mut a: u32 = 0; if false {{ a += 1 }}{} else if {}1 == 0 {{ a += 1 }}; a }}\nx: u32\nfn main() {{ skip }}\n",
            " else if false { a += 1 }".repeat(10),
            "~".repeat(969)
        ),
        format!(
            "{e}const fn id(a: u32) -> u32 {{ a }}\nconst fn f() -> u32 {{ {} }}\nx: u32\nfn main() {{ skip }}\n",
            calls(82)
        ),
        format!(
            "{e}const fn f() -> u32 {{ let t = (1, {}1); 1 }}\nx: u32\nfn main() {{ skip }}\n",
            "~".repeat(967)
        ),
        format!(
            "{e}struct P {{ x: u32 }}\nconst fn f() -> u32 {{ let p = P {{ x: {}1 }}; 1 }}\nx: u32\nfn main() {{ skip }}\n",
            "~".repeat(966)
        ),
        format!(
            "{e}const fn f() -> u32 {{ if true {{ {}1 }} else {{ 0 }} }}\nx: u32\nfn main() {{ skip }}\n",
            "~".repeat(978)
        ),
        format!(
            "{e}const fn f() -> u32 {{ {} }}\nx: u32\nfn main() {{ skip }}\n",
            chain("1", 1001)
        ),
    ];
    for src in &refused {
        assert_too_deep(src);
    }
    let accepted = [
        format!("x\nprocedure main\n  x += {}\n", parens(89, "1")),
        format!("const N = {}\nx\nprocedure main\n  skip\n", parens(89, "1")),
        format!(
            "x\nprocedure main\n  for i = {} to 1 do skip rof\n",
            parens(89, "0")
        ),
        format!(
            "x\nprocedure main\n  requires {} == 0\n  x += 1\n",
            parens(89, "x")
        ),
        format!(
            "x\nprocedure main\n  from x == 0 invariant {} == 0 do x += 1 until x == 1\n",
            parens(88, "x")
        ),
        format!("x\nprocedure main\n  x += {}1\n", "!".repeat(983)),
        format!("x\nprocedure main\n  x += ({}1)\n", "!".repeat(972)),
        format!(
            "x\nprocedure main\n  {}\n",
            nest(328, "if 1 then ", "skip", " fi 1")
        ),
        format!(
            "x\nprocedure main\n  {}\n",
            nest(328, "from 1 do ", "skip", " until 1")
        ),
        format!(
            "x\nprocedure main\n  {}\n",
            nest(331, "with skip do ", "skip", " end")
        ),
        format!("x\nprocedure main\n  {}\n", locals(328, false)),
        format!("x\nprocedure main\n  x += {}\n", lanes(81)),
        format!(
            "x\nprocedure main\n  {}\n",
            nest(
                10,
                "if 1 then ",
                &format!("x += {}1", "!".repeat(953)),
                " fi 1"
            )
        ),
        format!("{e}x: u32\nfn main() {{\n  x += {}\n}}\n", parens(75, "1")),
        format!(
            "{e}const N = {}\nx: u32\nfn main() {{ skip }}\n",
            parens(75, "1")
        ),
        format!("{e}x: u32\nfn main() {{\n  x += {}1\n}}\n", "~".repeat(980)),
        format!(
            "{e}const N = {}1\nx: u32\nfn main() {{ skip }}\n",
            "~".repeat(981)
        ),
        format!(
            "{e}x: u32\nfn main() {{\n  {}\n}}\n",
            nest(245, "if 1 { ", "skip", " } fi 1")
        ),
        format!(
            "{e}x: u32\nfn main() {{\n  if 0 {{ skip }}{}\n}}\n",
            " else if 0 { skip }".repeat(979)
        ),
        format!(
            "{e}x: u32\nfn main() {{\n  {}\n}}\n",
            nest(10, "if 1 { ", &format!("x += {}1", "~".repeat(940)), " }")
        ),
        format!(
            "{e}x: u32\nfn main() {{\n  if 0 {{ skip }}{} else {{ x += {}1 }}\n}}\n",
            " else if 0 { skip }".repeat(10),
            "~".repeat(966)
        ),
        format!(
            "{e}const fn f() -> u32 {{ return {} }}\nx: u32\nfn main() {{ skip }}\n",
            parens(75, "1")
        ),
        format!(
            "{e}const fn f() -> u32 {{ let a = {}; a }}\nx: u32\nfn main() {{ skip }}\n",
            parens(75, "1")
        ),
        format!(
            "{e}const fn f() -> u32 {{ {}1 }}\nx: u32\nfn main() {{ skip }}\n",
            "~".repeat(980)
        ),
        format!(
            "{e}const fn f() -> u32 {{ let mut a: u32 = 0; {}; a }}\nx: u32\nfn main() {{ skip }}\n",
            nest(326, "if true { ", "a += 1", " }")
        ),
        format!(
            "{e}const fn f() -> u32 {{ let mut a: u32 = 0; {}; a }}\nx: u32\nfn main() {{ skip }}\n",
            nest(326, "while false { ", "a += 1", " }")
        ),
        format!(
            "{e}const fn f() -> u32 {{ let mut a: u32 = 0; if false {{ a += 1 }}{}; a }}\nx: u32\nfn main() {{ skip }}\n",
            " else if false { a += 1 }".repeat(976)
        ),
        format!(
            "{e}const fn f() -> u32 {{ let mut a: u32 = 0; {}; a }}\nx: u32\nfn main() {{ skip }}\n",
            nest(
                10,
                "if true { ",
                &format!("a += {}1", "~".repeat(949)),
                " }"
            )
        ),
        format!(
            "{e}const fn f() -> u32 {{ let mut a: u32 = 0; if false {{ a += 1 }}{} else if {}1 == 0 {{ a += 1 }}; a }}\nx: u32\nfn main() {{ skip }}\n",
            " else if false { a += 1 }".repeat(10),
            "~".repeat(968)
        ),
        format!(
            "{e}const fn id(a: u32) -> u32 {{ a }}\nconst fn f() -> u32 {{ {} }}\nx: u32\nfn main() {{ skip }}\n",
            calls(81)
        ),
        format!(
            "{e}const fn f() -> u32 {{ let t = (1, {}1); 1 }}\nx: u32\nfn main() {{ skip }}\n",
            "~".repeat(966)
        ),
        format!(
            "{e}struct P {{ x: u32 }}\nconst fn f() -> u32 {{ let p = P {{ x: {}1 }}; 1 }}\nx: u32\nfn main() {{ skip }}\n",
            "~".repeat(965)
        ),
        format!(
            "{e}const fn f() -> u32 {{ if true {{ {}1 }} else {{ 0 }} }}\nx: u32\nfn main() {{ skip }}\n",
            "~".repeat(977)
        ),
        format!(
            "{e}const fn f() -> u32 {{ {} }}\nx: u32\nfn main() {{ skip }}\n",
            chain("1", 1000)
        ),
    ];
    for src in &accepted {
        assert_depth_ok(src);
    }
}

#[test]
fn stage1_matches_ed2026_untyped_for_bound_rules() {
    for src in [
        "x\nprocedure main\n  for i = 0 | (-1 ^ 255 + 65536 < 3)..4 do x += i rof\n",
        "x\nprocedure main\n  for i = 0 | (1 <$ 200 >>$ 200)..4 do x += i rof\n",
        "x\nprocedure main\n  for i = 0 to 1 << (2 < 3) do x += i rof\n",
        "x\nprocedure main\n  for i = -1 to 4 do x += i rof\n",
    ] {
        let f = Temp::with("ed26_bad_bound.rc", src);
        let r = recant(&["check".as_ref(), f.path().as_os_str()]);
        assert_eq!(r.code, Exit::Diagnostics, "{src}: {r:?}");
        assert!(emitted(f.path()).is_none(), "wrongly accepted: {src}");
    }
    for src in [
        "x\nprocedure main\n  for i = 0 | (-1 ^ 255 + 65536 < 3) to 4 do x += i rof\n",
        "x\nprocedure main\n  for i = 0 | (1 <$ 200 >>$ 200) to 4 do x += i rof\n",
        "x\nprocedure main\n  for i = 0 to 4 / (2 < 3) do x += i rof\n",
    ] {
        let f = Temp::with("ed26_ok_bound.rc", src);
        let r = recant(&["check".as_ref(), f.path().as_os_str()]);
        assert_eq!(r.code, Exit::Ok, "{src}: {r:?}");
        let part = emitted(f.path()).expect("stage 1 must accept");
        let n = crate::selfhost_emit::native(&part);
        let path = f.path().to_str().expect("path");
        let got = crate::selfhost_emit::exec(n.bin.path(), &["--store", "0,0"]);
        assert_eq!(
            got,
            (
                Some(0),
                crate::selfhost_consts::rust_run(path, "0,0", false)
            ),
            "{src}"
        );
        let end = got.1.trim_matches(['[', ']']).replace(", ", ",");
        let back = crate::selfhost_emit::exec(n.bin.path(), &["--backward", "--store", &end]);
        assert_eq!(
            back,
            (Some(0), crate::selfhost_consts::rust_run(path, &end, true)),
            "{src} back {end}"
        );
    }
}
