#![doc = "Negative, conflict, precedence, and boundary checks for const fn hole inference."]
use recant_ast::diag::Code;
use recant_syntax::parse_checked;
use std::path::Path;

const HEADER: &str = r#"edition "2027"
const fn phase<const N: u32, const P: u32, const S: u32>(bank: [i32; N]) -> [i32; (N - P + S - 1) / S] {
  [bank[i] for i in (P..N).step_by(S)]
}
const fn same<const N: u32, const K: u32>(a: [u32; N], b: [u32; N]) -> u32 { a[0] + b[0] + K }
const fn mix<const N: u32, const M: u32>(a: [u32; N], b: [u32; M]) -> u32 { a[0] + b[0] }
const fn matrix<const R: u32, const C: u32>(g: [[u32; C]; R]) -> u32 { g[0][0] }
const fn iota<const N: u32>() -> [u32; N] { [i for i in 0..N] }
const fn mk<const N: u32, const M: u32>(a: [u32; N]) -> [u32; M] { [a[0]; M] }
const fn plus1<const N: u32, const K: u32>(a: [u32; N + 1]) -> u32 { a[0] + K }
const fn plain(x: u32) -> u32 { x }
const fn mix_bytes<const A: u32, const B: u32>(raw: [u8; A], vals: [u32; B]) -> u32 { (raw[0] as u32) + vals[0] }
const H: [i32; 16] = [-300, -200, 0, 500, 1300, 2300, 3200, 3700, 3700, 3200, 2300, 1300, 500, 0, -200, -300]
const U: [u32; 16] = [0; 16]
"#;

fn reject(source: &str, needle: &str) {
    let errors = parse_checked(source).expect_err(source);
    assert!(
        errors.iter().any(|e| e.code == Code::InvalidConst),
        "{source}\n{errors:?}"
    );
    if !needle.is_empty() {
        assert!(
            errors.iter().any(|e| e.message.contains(needle)),
            "{source}\nexpected `{needle}` in {errors:?}"
        );
    }
}

fn reject_with_lib(lib: &str, source: &str, needle: &str) {
    let read = |path: &Path| -> std::io::Result<String> {
        if path.file_name().is_some_and(|n| n == "lib.rc") {
            Ok(lib.into())
        } else {
            Err(std::io::ErrorKind::NotFound.into())
        }
    };
    let errors = recant_syntax::contracts::parse_file_with(Path::new("main.rc"), source, &read)
        .expect_err(source);
    if !needle.is_empty() {
        assert!(
            errors.iter().any(|e| e.message.contains(needle)),
            "{source}\nexpected `{needle}` in {errors:?}"
        );
    }
}

#[test]
fn omitted_const_arguments_keep_byte_literal_diagnostics() {
    let source = format!(
        r#"{HEADER}
const fn taps<const M: u32>(cfg: [u8; 8], h: [i32; M]) -> [i32; M] {{ h }}
const fn pair<const M: u32>(arg: ([u8; 8], [i32; M])) -> [i32; M] {{ arg.1 }}
"#
    );
    for (call, reason) in [
        (
            r#"taps(b"FIR_Q15_", H)"#,
            "unsupported constant literal element",
        ),
        (
            r#"pair((b"FIR_Q15_", H))"#,
            "index requires a constant array",
        ),
    ] {
        let body = format!("{source}const BANK = {call}\nfn main() {{}}\n");
        reject(&body, reason);
        let partial = body
            .replace(" = taps(", " = taps::<_>(")
            .replace(" = pair(", " = pair::<_>(");
        parse_checked(&partial).unwrap_or_else(|e| panic!("{partial}\n{e:?}"));
    }
}

#[test]
fn conflicts_missing_evidence_arity_and_no_guessing() {
    for (call, needle) in [
        ("same::<_, 5>([1, 2], [1, 2, 3])", "conflicting"),
        ("mix::<4, _>([1, 2], [1, 2, 3])", "conflicting"),
        ("matrix::<3, _>([[1, 2, 3], [4, 5, 6]])", "conflicting"),
        ("matrix::<_, 4>([[1, 2, 3], [4, 5, 6]])", "conflicting"),
        ("phase::<16, _, 3>(H)[0]", "cannot infer"),
        ("phase::<16, 0, _>(H)[0]", "cannot infer"),
        ("phase::<_, _, 3>(H)[0]", "cannot infer"),
        ("iota::<_>()[0]", "cannot infer"),
        ("mk::<_, _>([1, 2])[0]", "cannot infer"),
        ("plus1::<_, 0>([1, 2, 3])", "cannot infer"),
        ("mix_bytes::<_, 2>(b\"abc\", [1, 2])", "cannot infer"),
        ("phase::<_, 0>(H)[0]", "arity"),
        ("phase::<_, 0, 3, 4>(H)[0]", "arity"),
        ("plain::<_>(1)", "arity"),
        ("same::<_, 1, 2>([1, 2], [1, 2])", "arity"),
        ("phase::<_, 0, 3>(U)[0]", "mismatch"),
        ("phase::<(_), 0, 3>(H)[0]", ""),
        ("phase::<_ + 0, 0, 3>(H)[0]", ""),
        ("phase::<0 + _, 0, 3>(H)[0]", ""),
        ("phase::<_ * 1, 0, 3>(H)[0]", ""),
        ("phase::<-_, 0, 3>(H)[0]", ""),
        ("phase::<16, 0, 3>(_)[0]", ""),
    ] {
        for context in [
            format!("const X = {call}"),
            format!("const fn unused() -> i32 {{ ({call}) as i32 }}"),
            format!("const fn unused() -> i32 {{ if false {{ return ({call}) as i32 }}; 0 }}"),
            format!(
                "const fn unused() -> i32 {{ match 0 {{ 1 => {{ return ({call}) as i32 }}, _ => {{ return 0 }} }} }}"
            ),
        ] {
            let source = format!("{HEADER}{context}\nfn main() {{}}\n");
            reject(&source, needle);
        }
    }

    for decl in [
        "const X: [u32; 4] = iota::<_>()",
        "const X: [u32; 4] = mk::<_, _>([1, 2])",
    ] {
        let source = format!("{HEADER}{decl}\nfn main() {{}}\n");
        reject(&source, "cannot infer");
    }
}

#[test]
fn unused_generic_conflicts_and_deferred_element_and_specialization_safety() {
    for (body, needle) in [
        (
            "const fn unused<const K: u32, const L: u32>(a: [u32; K], b: [u32; L]) -> u32 { same::<_, 1>(a, b) }",
            "conflicting",
        ),
        (
            "const fn unused<const K: u32>(a: [u32; K]) -> u32 { mix::<3, _>([1, 2], a) }",
            "conflicting",
        ),
        (
            "const fn unused<const K: u32>(a: [u32; K]) -> u32 { mix::<K, _>([1, 2], a) }",
            "conflicting",
        ),
        (
            "const fn unused<const M: u32>(u: [u32; M]) -> i32 { let sub = [u[i] for i in (0..M).step_by(2)]; phase::<_, 0, 3>(sub)[0] }",
            "mismatch",
        ),
        (
            "const fn unused<const M: u32>(u: [i32; M]) -> i32 { let sub = [u[i] for i in (0..M).step_by(2)]; phase::<_, 0, 0>(sub)[0] }",
            "step_by",
        ),
        (
            "const fn f<const N: u32>(a: [i32; N]) -> [i32; 3] { let sub = [a[i] for i in (0..N).step_by(2)]; phase::<_, 0, 1>(sub) }\nconst X = f::<4>([1, 2, 3, 4])",
            "mismatch",
        ),
    ] {
        let source = format!("{HEADER}{body}\nfn main() {{}}\n");
        reject(&source, needle);
    }
}

#[test]
fn binding_precedence_preserves_errors_for_all_bound_underscores() {
    for (extra, needle) in [
        (
            "const _: u32 = 15\nconst A: [i32; 6] = phase::<_, 0, 3>(H)",
            "length mismatch",
        ),
        ("const _: bool = true\nconst A = phase::<_, 0, 3>(H)", "u32"),
        ("const _: i32 = -1\nconst A = phase::<_, 0, 3>(H)", "u32"),
        (
            "const _ = 4294967296\nconst A = phase::<_, 0, 3>(H)",
            "outside u32 range",
        ),
        (
            "const _: [i32; 2] = [1, 2]\nconst A = phase::<_, 0, 3>(H)",
            "constant scalar",
        ),
        (
            "const _ = missing\nconst A = phase::<_, 0, 3>(H)",
            "not a declared const",
        ),
        (
            "const A: [i32; 6] = phase::<_, 0, 3>(H)\nconst _: u32 = 15",
            "length mismatch",
        ),
        ("const _: u32 = (phase::<_, 0, 3>(H)[0] as u32)", "cyclic"),
        (
            "const fn outer<const _: u32>(bank: [i32; 16]) -> [i32; 6] { phase::<_, 0, 3>(bank) }",
            "mismatch",
        ),
        (
            "const fn outer<const _: u32>(bank: [i32; _]) -> [i32; (_ + 2) / 3] { phase::<_, 0, 3>(bank) }\nconst X = outer::<15>(H)",
            "length mismatch",
        ),
        (
            "_: u32\nconst A: [i32; 6] = phase::<_, 0, 3>(H)",
            "not constant",
        ),
        (
            "const A: [i32; 6] = phase::<_, 0, 3>(H)\n_: u32",
            "not constant",
        ),
        (
            "_: [u32; 4]\nconst A: [i32; 6] = phase::<_, 0, 3>(H)",
            "not constant",
        ),
        (
            "struct _ { v: u32 }\nconst A: [i32; 6] = phase::<_, 0, 3>(H)",
            "not constant",
        ),
        (
            "enum _ { A }\nconst A: [i32; 6] = phase::<_, 0, 3>(H)",
            "not constant",
        ),
        (
            "type _ = u32\nconst A: [i32; 6] = phase::<_, 0, 3>(H)",
            "not constant",
        ),
        (
            "const fn _() -> u32 { 1 }\nconst A: [i32; 6] = phase::<_, 0, 3>(H)",
            "not constant",
        ),
        (
            "const fn caller(n: u32) -> i32 { phase::<n, 0, 3>(H)[0] }",
            "must be constant",
        ),
    ] {
        let source = format!("{HEADER}{extra}\nout: i32\nfn main() {{}}\n");
        reject(&source, needle);
    }

    for proc_body in [
        "const A: [i32; 6] = phase::<_, 0, 3>(H)\nout: i32\nfn _() {}\nfn main() {}",
        "out: i32\nfn helper(_: &u32, y: &mut i32) { y += phase::<_, 0, 3>(H)[0] }\nfn main() {}",
        "out: i32\nfn helper(_: &u32, y: &mut i32) ensures y == phase::<_, 0, 3>(H)[0] { y += 0 }\nfn main() {}",
        "out: i32\nfn main() { with { let _: u32 = 16 } do { out += phase::<_, 0, 3>(H)[0] } }",
        "out: i32\nfn main() { local _: u32 = 16 { out += phase::<_, 0, 3>(H)[0] } delocal _ = 16 }",
        "out: i32\nfn main() { for _ in 0..2 { out += phase::<_, 0, 3>(H)[0] } }",
        "out: i32\nfn run<const _: u32>() { out += phase::<_, 0, 3>(H)[0] }\nfn main() { cant run::<15>() }",
    ] {
        let source = format!("{HEADER}{proc_body}\n");
        reject(&source, "");
    }
}

#[test]
fn non_user_const_fn_positions_and_imported_bindings_stay_rejected() {
    for extra in [
        "const X = H.take::<_>()",
        "const X = H.skip::<_>()",
        "const X = H.chunks::<_>()",
        "const X = H.windows::<_>()",
        "const X = H.slice::<_, 4>()",
        "const X = H.slice::<0, _>()",
        "const X = H.repeat::<_>()",
        "const X = H.split_at::<_>()",
        "struct S { v: u32 }\nconst X = H.take::<_>()\nimpl S { const fn take<const N: u32>(self, a: [i32; N]) -> i32 { a[0] } }\nfn main() {}",
        "const X = u32::from_le_bytes::<_>([1, 2, 3, 4])",
        "enum E { V(u32) }\nconst X = E::V::<_>(1)",
        "const X = missing::<_>(H)",
        "struct Box<const N: u32> { data: [u32; N] }\nb: Box<_>",
        "struct Box<const N: u32> { data: [u32; N] }\nconst X = Box::<_>::VAL\nimpl<const N: u32> Box<N> { const VAL: u32 = N }\nfn main() {}",
        "x: [i32; 16]\nfn work<const N: u32, const K: u32>(a: &mut [i32; N]) { a[0] += (K as i32) }\nfn main() { cant work::<16, _>(&mut x) }",
        "x: [i32; 16]\nfn work<const N: u32, const K: u32>(a: &mut [i32; N]) { a[0] += (K as i32) }\nfn main() { cant work::<(_), 1>(&mut x) }",
    ] {
        let source = if extra.contains("fn main()") {
            format!("{HEADER}{extra}\n")
        } else {
            format!("{HEADER}{extra}\nfn main() {{}}\n")
        };
        reject(&source, "");
    }

    let body = HEADER.strip_prefix("edition \"2027\"\n").unwrap();
    let lib15 = "edition \"2027\"\nconst _: u32 = 15\nconst fn tag() -> u32 { 1 }\n";
    reject_with_lib(
        lib15,
        &format!(
            "edition \"2027\"\nimport \"lib.rc\"\n{body}const A: [i32; 6] = phase::<_, 0, 3>(H)\nfn main() {{}}\n"
        ),
        "length mismatch",
    );
    reject_with_lib(
        lib15,
        &format!(
            "edition \"2027\"\nimport \"lib.rc\" as lib\n{body}const A: [i32; 6] = phase::<lib::_, 0, 3>(H)\nfn main() {{}}\n"
        ),
        "length mismatch",
    );
    reject_with_lib(
        "edition \"2027\"\nconst fn tag() -> u32 { 1 }\n",
        &format!(
            "edition \"2027\"\nimport \"lib.rc\" as lib\n{body}const A: [i32; 6] = phase::<lib::_, 0, 3>(H)\nfn main() {{}}\n"
        ),
        "",
    );
    reject_with_lib(
        "edition \"2027\"\nconst fn tag() -> u32 { 1 }\n",
        &format!(
            "edition \"2027\"\nimport \"lib.rc\" as _\n{body}const A: [i32; 6] = phase::<_, 0, 3>(H)\nfn main() {{}}\n"
        ),
        "",
    );
    reject_with_lib(
        "edition \"2027\"\nfn _() {}\n",
        &format!(
            "edition \"2027\"\nimport \"lib.rc\"\n{body}const A: [i32; 6] = phase::<_, 0, 3>(H)\nfn main() {{}}\n"
        ),
        "",
    );
}
