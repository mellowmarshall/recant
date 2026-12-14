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
