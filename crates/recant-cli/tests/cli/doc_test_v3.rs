//! `recant test --doc` names the item of each doc-test as `recant doc --test`
//! does (#1676): one CST owner table for modern and legacy modules, and a
//! line heuristic for a file that does not parse, against the real binary.

use crate::support::{Ran, Temp, recant};
use recant_cli::exit::Exit;
use std::fs;

const FENCE: &str = "/// ```recant,compile_fail\n/// junk\n/// ```\n";

fn modern() -> String {
    let parts = [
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
    ];
    parts.join(FENCE)
}

const MODERN_ITEMS: [&str; 21] = [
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

fn legacy() -> String {
    let parts = [
        "//! Legacy.\nedition \"2026\"\nstruct Point { u32 px, u32 py }\n",
        "u32 x\n",
        "secret u32 k\n",
        "array u32 a[4]\n",
        "struct Point p\n",
        "procedure step\n  x += 1\n",
        "procedure main\n  call step\n",
    ];
    parts.join(FENCE)
}

const LEGACY_ITEMS: [&str; 6] = [
    "global x", "global k", "array a", "global p", "fn step", "fn main",
];

fn dir(tag: &str, src: &str) -> Temp {
    let dir = Temp::new(tag);
    fs::create_dir_all(dir.path()).unwrap();
    fs::write(dir.path().join("m.rc"), src).unwrap();
    dir
}

fn run(dir: &Temp, args: &[&str]) -> Ran {
    let mut all = args.to_vec();
    all.push(dir.path().to_str().unwrap());
    recant(&all)
}

#[doc = "Every `\"line\":N,\"item\":\"...\"` pair of a JSON report, in order."]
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

#[doc = "The `(line, item)` pairs of `recant doc --test` and `recant test --doc`, asserted equal."]
fn parity(dir: &Temp) -> Vec<(u32, String)> {
    let doc = run(dir, &["doc", "--test", "--json"]);
    assert_eq!(doc.code, Exit::Diagnostics, "{doc:?}");
    let listed = run(dir, &["test", "--doc", "--list", "--json"]);
    assert_eq!(listed.code, Exit::Ok, "{listed:?}");
    let ran = run(dir, &["test", "--doc", "--json"]);
    assert_eq!(ran.code, Exit::Diagnostics, "{ran:?}");
    let want = pairs(&doc.out);
    assert_eq!(pairs(&listed.out), want, "{}", listed.out);
    assert_eq!(pairs(&ran.out), want, "{}", ran.out);
    want
}

fn items(pairs: &[(u32, String)]) -> Vec<&str> {
    pairs.iter().map(|(_, item)| item.as_str()).collect()
}

#[test]
fn test_doc_items_match_doc_test_for_modern_modules() {
    let dir = dir("doc1676-modern", &modern());
    let got = parity(&dir);
    assert_eq!(items(&got), MODERN_ITEMS);
    let file = dir.path().join("m.rc");
    let file = file.to_str().unwrap();
    let bump = got.iter().find(|(_, i)| i == "fn Point::bump").unwrap().0;
    let r = run(&dir, &["test", "--doc"]);
    assert!(
        r.out.contains(&format!(
            "FAIL {file}:{bump}  fn Point::bump  [compile_fail]"
        )),
        "{}",
        r.out
    );
    let r = run(&dir, &["test", "--doc", "--format", "junit"]);
    assert!(
        r.out
            .contains(&format!("name=\"{file}:{bump} fn Point::bump\"")),
        "{}",
        r.out
    );
    let r = run(&dir, &["test", "--doc", "--format", "sarif"]);
    assert!(r.out.contains("doc-test (fn Buf::push): "), "{}", r.out);
    assert!(r.out.contains("doc-test (const assert): "), "{}", r.out);
}

#[test]
fn test_doc_items_match_doc_test_for_legacy_modules() {
    let dir = dir("doc1676-legacy", &legacy());
    assert_eq!(items(&parity(&dir)), LEGACY_ITEMS);
}

#[test]
fn test_doc_lists_items_of_unparseable_files() {
    let unowned = |i: &&str| i.replacen("Point::", "", 1).replacen("Buf::", "", 1);
    for (tag, src, want) in [
        (
            "doc1676-broken-modern",
            modern(),
            MODERN_ITEMS.iter().map(unowned).collect::<Vec<_>>(),
        ),
        (
            "doc1676-broken-legacy",
            legacy(),
            LEGACY_ITEMS.iter().map(unowned).collect(),
        ),
    ] {
        let broken = src.replacen("\"\n", "\"\n$$ $$\n", 1);
        let dir = dir(tag, &broken);
        let r = run(&dir, &["check"]);
        assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
        let r = run(&dir, &["test", "--doc", "--list", "--json"]);
        assert_eq!(r.code, Exit::Ok, "{r:?}");
        let got: Vec<String> = pairs(&r.out).into_iter().map(|(_, i)| i).collect();
        assert_eq!(got, want, "{}", r.out);
        let r = run(&dir, &["test", "--doc", "--list"]);
        assert_eq!(r.code, Exit::Ok, "{r:?}");
        assert!(
            r.out
                .contains(&format!("1 files, {} doc-tests", want.len())),
            "{}",
            r.out
        );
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
    let edge_dir = dir("doc1676-broken-edge", &edge);
    let r = run(&edge_dir, &["test", "--doc", "--list", "--json"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    let got: Vec<String> = pairs(&r.out).into_iter().map(|(_, i)| i).collect();
    assert_eq!(
        got,
        vec![
            "const assert_ok",
            "const assert",
            "fn b2",
            "fn b1",
            "array sa",
            "fn b3",
        ],
        "{}",
        r.out
    );
}
