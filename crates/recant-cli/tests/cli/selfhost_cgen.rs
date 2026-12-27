use crate::selfhost_emit::emitted;
use crate::selfhost_params::{first_diagnostic, marked, refused_at};
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const E: &str = "edition \"2027\"\n";
const A: &str = "const A: [u32; 4] = [3, 5, 7, 11]\nconst N = 2\nstruct P { x: u32, y: u32 }\n";
const MAIN: &str = "out: u32\nfn main() {\n  out += 1\n}\n";

pub(crate) fn refuse_all(cases: &[String]) {
    let mut bad = Vec::new();
    for case in cases {
        let (src, at) = marked(case);
        let (c, s) = (first_diagnostic(&src), refused_at(&src));
        if c != Some(at) || s != Some(at) {
            bad.push(format!("{src:?} marker {at} check {c:?} stage1 {s:?}"));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

pub(crate) fn accept_all(cases: &[String]) {
    for src in cases {
        let f = Temp::with("accepted.rc", src);
        let checked = recant(&["check".as_ref(), f.path().as_os_str()]);
        assert_eq!(checked.code, Exit::Ok, "{src}: {checked:?}");
        assert!(emitted(f.path()).is_some(), "{src}");
    }
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_refuses_a_const_array_index_in_an_array_size_where_check_does() {
    let cases: Vec<String> = [
        "const R: [u32; A[2]@] = [1, 2, 3]",
        "const R: [u32; A[0] @+ 2] = [1, 2]",
        "const R: [u32; A[N - 1]@] = [1, 2, 3, 4, 5]",
        "struct V { v: [u32; A[2]@] }",
        "struct W { v: [u32; 1 + A[0]@], w: u32 }",
        "a: [u32; A[2]@]",
        "a: [u32; 1 + A[2]@]",
        "a: [u32; A[1] @* 2]",
        "a: [u32; A[2]@..]",
        "a: [u32; A[2] @as u32]",
        "a: [u64; A[3]@]",
        "a: [u32; B[1]@]",
        "a: [u32; N[1]@]",
        "a: [u32; A[2][1]@]",
        "a: [u32; A[2][1] @+ 1]",
        "a: [u32; A[2].x@]",
        "a: [u32; A[2].x.y@]",
        "a: [u32; A[A[1]]@]",
        "a: [u32; A[(1)]@]",
        "a: [u32; len(A) + A[1]@]",
        "a: [u32; A[1] @== 1]",
        "a: [u32; A[@]]",
        "a: [u32; A[1 + @]]",
    ]
    .iter()
    .map(|d| format!("{E}{A}{d}\n{MAIN}"))
    .collect();
    refuse_all(&cases);
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_accepts_a_parenthesized_const_array_index_in_an_array_size() {
    let cases: Vec<String> = [
        "a: [u32; (A[2])]",
        "a: [u32; 1 + (A[2])]",
        "const R: [u32; (A[0]) + 2] = [1, 2, 3, 4, 5]",
    ]
    .iter()
    .map(|d| format!("{E}{A}{d}\n{MAIN}"))
    .collect();
    accept_all(&cases);
}
