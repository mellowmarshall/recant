use crate::doc_gates_and_tests::{has, lacks, on, tree};
use recant_cli::exit::Exit;
use std::fs;
use std::path::Path;

const FENCE: &str = "/// ```recant,compile_fail\n/// junk\n/// ```\n";
const SEC1: &str = "edition \"2027\"\nsecret k: u32\np: u32\nfn main() { if k == 1 { p += 1 } }\n// run: [1, 0] -> [1, 1]";
const SEC14: &str = "edition \"2027\"\nsecret k: u32\np: u32\nfn main() { if k == 1 { p += k } }";
const WF: &str = "edition \"2027\"\nfn main() { y += 1 }";
const CLEAN_EX: &str = "a b\nprocedure main\n  b += a\n// run: [3, 0] -> [3, 3]";
const BURN_EX: &str = "a b\nprocedure main\n  if a == 0 then skip else b += a; burn a fi b == 0\n// run: [3, 0] -> [0, 3] with horizon";

fn build_cases(cases: &[(&str, &str, &str)]) -> String {
    let mut s = String::from("//! Cases.\nedition \"2027\"\n");
    for (name, info, body) in cases {
        s.push_str(&format!("/// Case.\n///\n/// ```{info}\n"));
        for l in body.lines() {
            s.push_str(&format!("/// {l}\n"));
        }
        s.push_str(&format!("/// ```\nfn {name}() {{}}\n"));
    }
    s
}

fn pairs(json: &str) -> Vec<(u32, String)> {
    json.split("\"line\":")
        .skip(1)
        .filter_map(|rest| {
            let (line, rest) = rest.split_once(",\"item\":\"")?;
            let (item, _) = rest.split_once('"')?;
            Some((line.parse().ok()?, item.to_owned()))
        })
        .collect()
}

#[test]
fn doc_test_and_test_doc_item_owner_parity() {
    let modern = [
        "//! Modern.\nedition \"2027\"\n",
        "const K: u32 = 3\n",
        "const assert 1 == 1\n",
        "const assert(1 == 1)\n",
        "type Word = u32\n",
        "struct Point { x: u32, y: u32 }\n",
        "enum Mode { A, B }\n",
        "secret s: u32\n",
        "a: [u32; 4]\n",
        "secret b: [u32; 4]\n",
        "const fn twice(v: u32) -> u32 { v * 2 }\n",
        "struct Buf<const N: u32> { n: u32 }\nimpl Point {\n",
        "const K2: u32 = 7\n",
        "const fn cf(v: u32) -> u32 { v + 1 }\n",
        "fn bump(&mut self) { self.x += 1 }\n}\nimpl<const N: u32> Buf<N> {\n",
        "const CAP: u32 = N\n",
        "const fn len() -> u32 { N }\n",
        "fn push(&mut self) { self.n += 1 }\n}\n",
        "#[budget(\n    erased_bits <= 0\n)]\nfn step() { s += 1 }\n#[budget(erased_bits <= 0)]\n",
        "fn helper() { s += 1 }\n",
        "fn main() { call step() }\n",
        "",
    ]
    .join(FENCE);
    let legacy = [
        "//! Legacy.\nedition \"2026\"\nstruct Point { u32 px, u32 py }\n",
        "u32 x\n",
        "secret u32 k\n",
        "array u32 a[4]\n",
        "struct Point p\n",
        "procedure step\n  x += 1\n",
        "procedure main\n  call step\n",
    ]
    .join(FENCE);
    let modern_want = [
        "const K",
        "const assert",
        "const assert",
        "type Word",
        "struct Point",
        "enum Mode",
        "global s",
        "array a",
        "array b",
        "const fn twice",
        "struct Buf",
        "const Point::K2",
        "const fn Point::cf",
        "fn Point::bump",
        "const Buf::CAP",
        "const fn Buf::len",
        "fn Buf::push",
        "fn step",
        "fn helper",
        "fn main",
        "module",
    ];
    let legacy_want = [
        "global x", "global k", "array a", "global p", "fn step", "fn main",
    ];
    for (tag, src, want) in [
        ("par-mod", &modern, &modern_want[..]),
        ("par-leg", &legacy, &legacy_want[..]),
    ] {
        let d = tree(tag, &[("m.rc", src)]);
        let doc = on(d.path(), &["doc", "--test", "--json"]);
        let list = on(d.path(), &["test", "--doc", "--list", "--json"]);
        let ran = on(d.path(), &["test", "--doc", "--json"]);
        assert_eq!(
            (doc.code, list.code, ran.code),
            (Exit::Diagnostics, Exit::Ok, Exit::Diagnostics)
        );
        let p = pairs(&doc.out);
        assert_eq!(pairs(&list.out), p);
        assert_eq!(pairs(&ran.out), p);
        let names: Vec<&str> = p.iter().map(|(_, i)| i.as_str()).collect();
        assert_eq!(names, want);
        let broken = src.replacen("\"\n", "\"\n$$ $$\n", 1);
        let bd = tree(&format!("{tag}-brk"), &[("m.rc", &broken)]);
        let bl = on(bd.path(), &["test", "--doc", "--list", "--json"]);
        assert_eq!(bl.code, Exit::Ok);
        let got: Vec<String> = pairs(&bl.out).into_iter().map(|(_, i)| i).collect();
        let exp: Vec<String> = want
            .iter()
            .map(|i| i.replacen("Point::", "", 1).replacen("Buf::", "", 1))
            .collect();
        assert_eq!(got, exp);
    }
    let edge = [
        "edition \"2027\"\n$$ $$\n",
        "const assert_ok: u32 = 1\n",
        "const assert 1 == 1\n",
        "#[budget(erased_bits <= 0)] // note\nfn b2() {}\n",
        "#[budget(erased_bits <= 0)] fn b1() {}\n",
        "sa: secret [u32; 4]\n",
        "#[doc = \"https://example.com\"]\nfn b3() {}\n",
    ]
    .join(FENCE);
    let ed = tree("par-edge", &[("m.rc", &edge)]);
    let er = on(ed.path(), &["test", "--doc", "--list", "--json"]);
    assert_eq!(er.code, Exit::Ok);
    let eg: Vec<String> = pairs(&er.out).into_iter().map(|(_, i)| i).collect();
    assert_eq!(
        eg,
        [
            "const assert_ok",
            "const assert",
            "fn b2",
            "fn b1",
            "array sa",
            "fn b3",
        ]
    );
}

#[test]
fn doc_compile_fail_codes_under_doc_test_and_test_doc() {
    let cases = [
        ("code_ok", "recant,compile_fail(R-SEC-001)", SEC1),
        ("code_wrong", "recant,compile_fail(R-SEC-001)", WF),
        ("code_clean", "rc compile_fail(R-SEC-001)", CLEAN_EX),
        (
            "multi_ok",
            "recant,compile_fail(R-SEC-001, R-SEC-004)",
            SEC14,
        ),
        (
            "repeat_ok",
            "recant,compile_fail(R-SEC-001),compile_fail(R-SEC-004)",
            SEC14,
        ),
        (
            "multi_missing",
            "recant,compile_fail(R-SEC-001, R-SEC-004)",
            SEC1,
        ),
        ("bare_ok", "recant,compile_fail", WF),
        (
            "bare_and_code",
            "recant,compile_fail,compile_fail(R-SEC-004)",
            SEC1,
        ),
        ("ignored", "recant,ignore,compile_fail(R-SEC-999)", SEC1),
        ("unknown", "recant,compile_fail(R-SEC-999)", SEC1),
        ("empty", "recant,compile_fail()", SEC1),
        ("unclosed", "recant,compile_fail(R-SEC-001", SEC1),
        ("trailing_comma", "recant,compile_fail(R-SEC-001,)", SEC1),
        ("equals", "recant,compile_fail=R-SEC-001", SEC1),
    ];
    let dir = tree("doc-cf-codes", &[("cases.rc", &build_cases(&cases))]);
    let r = on(dir.path(), &["doc", "--test"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    has(
        &r.out,
        &[
            "14 doc-tests: 4 passed, 9 failed, 1 ignored",
            "(fn code_wrong): compile_fail expected R-SEC-001 but the check reported R-WF-003:",
            "(fn code_clean): a `compile_fail(R-SEC-001)` block checked without error",
            "(fn multi_missing): compile_fail expected R-SEC-004 but the check reported R-SEC-001:",
            "(fn unknown): unknown diagnostic code `R-SEC-999` in `compile_fail(R-SEC-999)`",
            "(fn empty): malformed doc-test modifier `compile_fail()`",
            "(fn unclosed): malformed doc-test modifier `compile_fail(R-SEC-001`",
            "(fn equals): malformed doc-test modifier `compile_fail=R-SEC-001`",
        ],
    );
    for ok in ["code_ok", "multi_ok", "repeat_ok", "bare_ok", "ignored"] {
        lacks(&r.out, &[&format!("(fn {ok})")]);
    }
    let td = on(dir.path(), &["test", "--doc"]);
    assert_eq!(td.code, Exit::Diagnostics, "{td:?}");
    has(
        &td.out,
        &[
            "FAIL  1 files, 4/14 doc-tests passed (9 failed, 1 ignored)",
            "fn multi_ok  [compile_fail(R-SEC-001, R-SEC-004)]\n",
        ],
    );
    let lj = on(dir.path(), &["test", "--doc", "--list", "--json"]);
    assert_eq!(lj.code, Exit::Ok);
    let multi_json = "\"item\":\"fn multi_ok\",\"modifiers\":[\"compile_fail(R-SEC-001, R-SEC-004)\"],\"unclosed\":false}";
    has(&lj.out, &[multi_json]);
}

#[test]
fn doc_zero_burn_and_unknown_modifiers_with_opt() {
    let bad_run = "a b\nprocedure main\n  b += a\n// run: [3, 0] -> [9, 9]";
    let cases = [
        ("zb_clean", "recant,zero_burn", CLEAN_EX),
        ("nr_zb_clean", "recant,no_run,zero_burn", bad_run),
        ("plain_burn", "recant", BURN_EX),
        ("zb_burn", "recant,zero_burn", BURN_EX),
        ("nr_zb_burn", "recant,no_run,zero_burn", BURN_EX),
        ("u_compiel", "recant,compiel_fail", CLEAN_EX),
        ("u_dash", "recant,compile-fail", WF),
        ("u_panic", "recant,should_panic", CLEAN_EX),
        ("u_zero_burn_x", "recant,zero_burn(x)", CLEAN_EX),
        ("c_bare", "recant,compile_fail,zero_burn", WF),
        ("c_code", "recant,compile_fail(R-WF-003),zero_burn", WF),
        ("i_conflict", "recant,ignore,compile_fail,zero_burn", WF),
    ];
    let dir = tree("doc-zb", &[("cases.rc", &build_cases(&cases))]);
    let burns = "--zero-burn failed: 1 burn/unburn instruction(s) in `main`";
    let conflict =
        "conflicting doc-test modifiers: `compile_fail` cannot be combined with `zero_burn`";
    let r = on(dir.path(), &["doc", "--test"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    has(
        &r.out,
        &[
            "12 doc-tests: 3 passed, 8 failed, 1 ignored",
            &format!("(fn zb_burn): {burns}"),
            &format!("(fn nr_zb_burn): {burns}"),
            "(fn u_compiel): unknown doc-test modifier `compiel_fail`",
            &format!("(fn c_bare): {conflict}"),
            &format!("(fn c_code): {conflict}"),
        ],
    );
    for ok in ["zb_clean", "nr_zb_clean", "plain_burn", "i_conflict"] {
        lacks(&r.out, &[&format!("(fn {ok})")]);
    }
    let td = on(dir.path(), &["test", "--doc", "--json"]);
    assert_eq!(td.code, Exit::Diagnostics);
    has(
        &td.out,
        &[
            "\"doctests_total\":12,\"doctests_passed\":3,\"doctests_failed\":8,\"doctests_ignored\":1,",
            "\"item\":\"fn zb_clean\",\"modifiers\":[\"zero_burn\"],\"status\":\"passed\"",
        ],
    );
    for fmt in ["junit", "sarif"] {
        let f = on(dir.path(), &["test", "--doc", "--format", fmt]);
        assert_eq!(f.code, Exit::Diagnostics);
        has(
            &f.out,
            &[
                "zero-burn failed",
                "conflicting doc-test modifiers",
                "unknown doc-test modifier `compiel_fail`",
            ],
        );
    }
    let opt_src = build_cases(&[
        ("zb_clean", "recant,zero_burn", CLEAN_EX),
        ("zb_burn", "recant,zero_burn", BURN_EX),
    ]);
    let opt_dir = tree("doc-zb-opt", &[("cases.rc", &opt_src)]);
    for args in [&["doc", "--test", "--opt"][..], &["test", "--doc", "--opt"]] {
        let r = on(opt_dir.path(), args);
        assert_eq!(r.code, Exit::Diagnostics, "{args:?}: {r:?}");
        has(&r.out, &[burns]);
    }
}

#[test]
fn doc_recant_toml_energy_params_and_const_assert_owners() {
    let toml = "[package]\nname = \"p\"\nversion = \"1\"\n[energy]\nparams = \"energy/params\"\n";
    let read_p = |n: &str| {
        let p = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../recant-energy/params/{n}"));
        fs::read_to_string(p).unwrap()
    };
    let module = "//! M.\nedition \"2027\"\n/// X.\nx: u32\n/// Main.\nfn main() { x += 1 }\n";
    let low = read_p("stage2_1mhz.params");
    let dir = tree(
        "doc-params",
        &[
            ("recant.toml", toml),
            ("energy/params", &low),
            ("src/m.rc", module),
        ],
    );
    let src = dir.path().join("src");
    let low_r = on(&src, &["doc", "--json"]);
    has(&low_r.out, &["{\"label\":\"UNCALIBRATED (stage2-1MHz"]);
    let high = dir.path().join("high.params");
    fs::write(&high, read_p("stage2_10mhz.params")).unwrap();
    let over = on(&src, &["doc", "--json", "--params", high.to_str().unwrap()]);
    has(&over.out, &["{\"label\":\"CALIBRATED (stage2-10MHz"]);
    lacks(&over.out, &["stage2-1MHz"]);
    let missing_toml = toml.replace("energy/params", "energy/missing");
    fs::write(dir.path().join("recant.toml"), missing_toml).unwrap();
    assert_eq!(on(&src, &["doc"]).code, Exit::Io);
    assert_eq!(on(&src, &["doc", "--check"]).code, Exit::Ok);
    assert_eq!(on(&src, &["doc", "--test"]).code, Exit::Ok);
    fs::write(dir.path().join("recant.toml"), format!("{toml}bad = [\n")).unwrap();
    let bad = on(&src, &["doc"]);
    assert_eq!(bad.code, Exit::Diagnostics);
    has(&bad.err, &["recant.toml:6:"]);

    let asserts = "//! Asserts.\nedition \"2027\"\n/// Holds; see [`Missing`].\n///\n/// ```recant\n/// edition \"2027\"\n/// fn main() { y += 1 }\n/// ```\nconst assert 1 < 2\nconst assert 2 < 3\n/// Next.\nfn next() {}\n";
    let ad = tree("doc-asserts", &[("a.rc", asserts)]);
    let r = on(ad.path(), &["doc", "--check", "--test"]);
    assert_eq!(r.code, Exit::Diagnostics);
    has(
        &r.out,
        &[
            "(const assert): `Missing`",
            "(const assert): 2:13: R-WF-003 undeclared",
        ],
    );
    lacks(&r.out, &["(fn next)"]);
    let ok_src = "//! Asserts.\nedition \"2027\"\n/// Holds.\nconst assert 1 < 2\nconst assert 2 < 3\n/// Next.\nfn next() {}\n";
    let ok = tree("doc-asserts-ok", &[("a.rc", ok_src)]);
    let r = on(ok.path(), &["doc", "--deny-missing-docs"]);
    assert_eq!(r.code, Exit::Ok);
    has(
        &r.out,
        &["doc coverage: 2/2 documented (100.0%)", "doc check: ok"],
    );
}
