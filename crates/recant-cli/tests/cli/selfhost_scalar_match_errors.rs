#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_matches_recant_check_on_scalar_match_errors() {
    let cases: &[(&str, &str)] = &[
        (
            "a: [u32; 2]\nfn main() {\n  match a[] {\n    1 => {},\n    _ => {},\n  }\n}\n",
            "R-SYN-001",
        ),
        (
            "x: u8\nfn main() {\n  match x {\n    -'0' => {},\n    _ => {},\n  }\n}\n",
            "R-SYN-001",
        ),
        (
            "x: u8\nfn main() {\n  match x {\n    -u8::MAX => {},\n    _ => {},\n  }\n}\n",
            "R-SYN-001",
        ),
        (
            "x: i8\nfn main() {\n  match x {\n    -i8::MIN => {},\n    _ => {},\n  }\n}\n",
            "R-SYN-001",
        ),
        (
            "x: bool\nfn main() {\n  match x {\n    bool::MIN => {},\n    _ => {},\n  }\n}\n",
            "R-WF-030",
        ),
        (
            "x: u8\nfn main() {\n  match x {\n    u8::FOO => {},\n    _ => {},\n  }\n}\n",
            "R-WF-030",
        ),
        (
            "x: u64\nfn main() {\n  match x {\n    u32::MAX => {},\n    _ => {},\n  }\n}\n",
            "R-WF-030",
        ),
        (
            "x: u8\nfn main() {\n  match x {\n    u8::BITS => {},\n    _ => {},\n  }\n}\n",
            "R-WF-030",
        ),
        (
            "x: i8\nfn main() {\n  match x {\n    '\\xff' => {},\n    _ => {},\n  }\n}\n",
            "R-WF-030",
        ),
        (
            "x: bool\nfn main() {\n  match x {\n    'a' => {},\n    _ => {},\n  }\n}\n",
            "R-WF-030",
        ),
        (
            "x: u8\nfn main() {\n  match x {\n    'z'..='a' => {},\n    _ => {},\n  }\n}\n",
            "R-WF-030",
        ),
        (
            "x: u8\nfn main() {\n  match x {\n    'a'..'a' => {},\n    _ => {},\n  }\n}\n",
            "R-WF-030",
        ),
        (
            "x: u8\nfn main() {\n  match x {\n    'a'..='f' => {},\n    'c' => {},\n    _ => {},\n  }\n}\n",
            "R-WF-030",
        ),
        (
            "ops: [u8; 2]\ni: u32\nfn main() {\n  match ops[i] {\n    0 => { ops[0] += 1 },\n    _ => {},\n  }\n}\n",
            "R-WF-004",
        ),
        (
            "ops: [u8; 2]\ni: u32\nfn main() {\n  match ops[i] {\n    0 => { i += 1 },\n    _ => {},\n  }\n}\n",
            "R-WF-004",
        ),
        (
            "ops: [u8; 2]\ni: u32\nfn bump(a: &mut [u8; 2]) {\n  a[0] += 1\n}\nfn main() {\n  match ops[i] {\n    0 => { cant bump(&mut ops) },\n    _ => {},\n  }\n}\n",
            "R-WF-004",
        ),
        (
            "ops: [u8; 2]\ni: u32\nfn bump(k: &mut u32) {\n  k += 1\n}\nfn main() {\n  match ops[i] {\n    0 => { cant bump(&mut i) },\n    _ => {},\n  }\n}\n",
            "R-WF-004",
        ),
        (
            "ops: [u8; 2]\ni: bool\nfn main() {\n  match ops[i] {\n    0 => {},\n    _ => {},\n  }\n}\n",
            "R-WF-027",
        ),
        (
            "ops: [u8; 2]\ni: i32\nfn main() {\n  match ops[i] {\n    0 => {},\n    _ => {},\n  }\n}\n",
            "R-WF-027",
        ),
        (
            "ops: [u8; 2]\ni: u64\nfn main() {\n  match ops[i] {\n    0 => {},\n    _ => {},\n  }\n}\n",
            "R-WF-027",
        ),
        (
            "ops: [u8; 2]\nsecret i: u32\nfn main() {\n  match ops[i] {\n    0 => {},\n    _ => {},\n  }\n}\n",
            "R-SEC-002",
        ),
        (
            "secret ops: [u8; 2]\ni: u32\nfn main() {\n  match ops[i] {\n    0 => {},\n    _ => {},\n  }\n}\n",
            "R-SEC-001",
        ),
        (
            "const A: [u8; 2] = [1, 2]\ni: u32\nfn main() {\n  match A[i] {\n    1 => {},\n    _ => {},\n  }\n}\n",
            "R-WF-016",
        ),
        (
            "const L = b\"ab\"\nfn main() {\n  match L[0] {\n    97 => {},\n    _ => {},\n  }\n}\n",
            "R-WF-016",
        ),
        (
            "a: [u8; 2]\ni: u32\nfn f(s: &[u8], k: &u32) {\n  match s[k] {\n    0 => {},\n    _ => {},\n  }\n}\nfn main() {\n  cant f(&a, &i)\n}\n",
            "R-WF-016",
        ),
    ];
    for (body, code) in cases {
        let src = format!("{E}{body}");
        check_refuse_both(&src, code);
    }
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_fails_closed_on_deferred_scalar_match_forms() {
    let cases = [
        format!(
            "{E}struct S {{ a: [u8; 2] }}\ns: S\ni: u32\nfn main() {{\n  match s.a[i] {{\n    0 => {{}},\n    _ => {{}},\n  }}\n}}\n"
        ),
        format!(
            "{E}struct P {{ x: u8 }}\npts: [P; 2]\ni: u32\nfn main() {{\n  match pts[i].x {{\n    0 => {{}},\n    _ => {{}},\n  }}\n}}\n"
        ),
        format!(
            "{E}a: [[u8; 2]; 2]\ni: u32\nfn main() {{\n  match a[i][0] {{\n    0 => {{}},\n    _ => {{}},\n  }}\n}}\n"
        ),
        format!(
            "{E}a: [u8; 2]\nb: [u32; 2]\ni: u32\nfn main() {{\n  match a[b[i]] {{\n    0 => {{}},\n    _ => {{}},\n  }}\n}}\n"
        ),
        format!("{E}x: u32\nfn main() {{\n  x += u8::MAX as u32\n}}\n"),
        format!("{E}const M: u8 = u8::MAX\nx: u8\nfn main() {{\n  x += M\n}}\n"),
        format!(
            "{E}enum E {{ A, B }}\nms: [E; 2]\ni: u32\nfn main() {{\n  match ms[i] {{\n    E::A => {{}},\n    E::B => {{}},\n  }}\n}}\n"
        ),
        format!(
            "{E}a: [u32; 2]\ni: u32\nout: u32\n#[budget(control <= 128)]\nfn main() {{\n  match a[i] {{\n    1 => {{ out += 1 }},\n    _ => {{}},\n  }}\n}}\n"
        ),
    ];
    for src in &cases {
        check_fail_closed(src);
    }
}
