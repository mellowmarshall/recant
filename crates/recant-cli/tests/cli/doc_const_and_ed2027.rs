use crate::doc_gates_and_tests::{has, tree};
use crate::doc_links_and_search::{GENERIC_SRC, LIBRARY, VALUES_SRC, doc};
use crate::lint_json::parse_json;
use crate::lint_uncompute::TempDir;
use crate::support::{examples_dir, recant};
use recant_cli::exit::Exit;
use std::fs;
use std::path::Path;

fn doc_views(path: &Path, stem: &str, tag: &str) -> (String, String, String) {
    let out = TempDir::new(tag);
    let out_dir = out.path().to_str().unwrap();
    let r = doc(path, &["--out", out_dir, "--format", "both", "--json"]);
    assert_eq!(r.code, Exit::Ok, "{tag}: {r:?}");
    let md = fs::read_to_string(out.path().join(format!("modules/{stem}.md"))).unwrap();
    let html = fs::read_to_string(out.path().join(format!("modules/{stem}.html"))).unwrap();
    (r.out, md, html)
}

#[test]
fn doc_const_fns_asserts_values_and_generic_impls() {
    let dir = tree(
        "doc-const-vals",
        &[
            ("values-lib.rc", LIBRARY),
            ("values.rc", VALUES_SRC),
            ("generic.rc", GENERIC_SRC),
        ],
    );
    let val = dir.path().join("values.rc");
    let (json, md, html) = doc_views(&val, "values", "doc-values-views");
    has(
        &json,
        &[
            r#"{"name":"fib","signature":"const fn fib(n: u32) -> u32","doc":"Fibonacci.","line":8}"#,
            r#"{"name":"shift","signature":"const fn shift<const K: u32>(x: u32) -> u32","doc":"Generic offset.","line":20}"#,
            r#"{"name":"Point::new","signature":"const fn new(x: u32, y: u32) -> Self","doc":"Make a point.","line":37}"#,
            r#"{"name":"Op::eval","signature":"const fn eval(self) -> u32","doc":null,"line":44}"#,
            r#""const_asserts":[{"expr":"TOTAL == 55","message":"</script><img src=x onerror=alert(1)>","doc":"Must hold.","line":30},{"expr":"N > 0","message":null,"doc":null,"line":31}]"#,
            r#"{"name":"TOTAL","expr":"fib(10)","value":"55","doc":null,"line":23}"#,
            r#"{"name":"IMPORTED","expr":"lib::BASE + 1","value":"8""#,
            r#"{"name":"Point::ORIGIN","expr":"Point::new(0, 0)","value":"Point { x: 0, y: 0 }""#,
        ],
    );
    assert!(!json.contains("inner body assert"));
    has(
        &md,
        &[
            "## Const Functions",
            "### `Point::bump`\n\n```recant\nconst fn bump(mut self) -> Self\n```",
            "## Compile-Time Assertions",
            "| `TOTAL` | `fib(10)` → `55` |",
        ],
    );
    has(
        &html,
        &[
            "<section class=\"card\" id=\"constfn.Point.norm2\">",
            "&lt;/script&gt;&lt;img src=x onerror=alert(1)&gt;",
        ],
    );
    assert!(!html.contains("</script><img"));

    let gen_src = "edition \"2027\"\n/// Fixed buffer.\nstruct Buf<const N: u32> { data: [u32; N] }\n/// Operation.\nenum Op { Nop, Add { a: u32, b: u32 } }\nconst SUM: u32 = Op::eval(Op::Add { a: 3, b: 4 }) + Buf::<4>::cap()\nb: Buf<4>\nx: u32\nimpl<const N: u32> Buf<N> {\n    /// Capacity.\n    const fn cap() -> u32 { N }\n    fn fill(&mut self) { self.data[0] += N }\n}\nimpl Op {\n    const fn eval(self) -> u32 { match self { Self::Add { a, b } => a + b, Self::Nop => 0 } }\n}\nfn main() { x += SUM }\n// run: [0, 0] -> [11, 0]\n";
    let out = tree("doc-gen-enum", &[("both.rc", gen_src)]);
    let both = out.path().join("both.rc");
    let (gjson, gmd, ghtml) = doc_views(&both, "both", "doc-both-views");
    let cap_md = "```recant\nimpl<const N: u32> Buf<N>\nconst fn cap() -> u32\n```";
    has(&gmd, &[cap_md]);
    let cap_html =
        "<pre><code>impl&lt;const N: u32&gt; Buf&lt;N&gt;\nconst fn cap() -&gt; u32</code></pre>";
    has(&ghtml, &[cap_html]);
    has(
        &gjson,
        &[
            r#"{"name":"Buf::cap","signature":"impl<const N: u32> Buf<N>\nconst fn cap() -> u32","doc":"Capacity.","line":11}"#,
            r#""variants":["Nop","Add { a: u32, b: u32 }"]"#,
            r#""value":"11""#,
        ],
    );
}

#[test]
fn doc_ed2027_tuples_composites_and_catalog() {
    let tuples = examples_dir().join("../ed2027/tuples.rc");
    let (tjson, tmd, thtml) = doc_views(&tuples, "tuples", "doc-tuples-views");
    for text in [&tmd, &thtml, &tjson] {
        has(
            text,
            &[
                "(u32, u32)",
                "((u32, u32), u64)",
                "[(u32, u32); 4]",
                "([u32; N], u32)",
            ],
        );
        assert!(!text.contains("$tuple"));
    }
    let s = parse_json(&tjson);
    let m = &s.field("modules").as_arr()[0];
    let has_nested = m.field("globals").as_arr().iter().any(|g| {
        g.field("name").as_str() == "nested" && g.field("type").as_str() == "((u32, u32), u64)"
    });
    assert!(has_nested);
    let has_add = m.field("procedures").as_arr().iter().any(|p| {
        p.field("name").as_str() == "add"
            && p.field("signature").as_str() == "fn add(value: &(u32, u32), dest: &mut Pair)"
    });
    assert!(has_add);

    let comp_src = "edition \"2027\"\ntype Pair = (u32, u64)\ntype Grid = [[u32; 4]; 3]\nstruct Shape { pair: (u32, u64), nested: ((u32, u32), u64), pairs: [(u32, u32); 4], grid: [[u32; 4]; 3] }\npair: (u32, u64)\ngrid: [[u32; 4]; 3]\nfn view(value: &(u32, u64), pairs: &[(u32, u32); 4], matrix: &[[u32; 4]; 3]) {}\nfn generic<const N: u32>(value: &([u32; N], u32)) {}\nfn main() {}\n";
    let comp_dir = tree("doc-comp", &[("comp.rc", comp_src)]);
    let comp = comp_dir.path().join("comp.rc");
    let (cjson, cmd, chtml) = doc_views(&comp, "comp", "doc-comp-views");
    for text in [&cmd, &chtml, &cjson] {
        has(
            text,
            &[
                "(u32, u64)",
                "((u32, u32), u64)",
                "[(u32, u32); 4]",
                "[[u32; 4]; 3]",
                "([u32; N], u32)",
            ],
        );
        assert!(!text.contains("$tuple"));
    }
    let parsed = parse_json(&cjson);
    let m = &parsed.field("modules").as_arr()[0];
    let arr = &m.field("arrays").as_arr()[0];
    assert_eq!(arr.field("type").as_str(), "[[u32; 4]; 3]");
    assert_eq!(m.field("type_aliases").as_arr().len(), 2);

    let scoped_names = [
        "bits", "signed", "fixed", "vec", "ring", "slice", "crypto", "dsp", "hash", "search",
        "matrix", "codec", "bignum",
    ];
    let ed_names = ["tuples", "retag_fsm", "scalar_casts", "scalar_match"];
    let mut args: Vec<String> = vec!["doc".into(), "--json".into()];
    for n in scoped_names {
        let p = examples_dir().join(format!("scoped/{n}.rc"));
        args.push(p.to_str().unwrap().to_owned());
    }
    for n in ed_names {
        let p = examples_dir().join(format!("../ed2027/{n}.rc"));
        args.push(p.to_str().unwrap().to_owned());
    }
    let r = recant(&args);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    assert!(!r.out.contains("$tuple") && !r.out.contains("\"type\":\"\""));
    let s = parse_json(&r.out);
    let mods = s.field("modules").as_arr();
    assert_eq!(mods.len(), scoped_names.len() + ed_names.len());
    for m in mods {
        let p = m.field("path").as_str();
        let ed = m.field("edition");
        if p.ends_with("signed.rc") {
            assert!(ed.is_null(), "{p}: {ed:?}");
        } else {
            assert_eq!(ed.as_str(), "2027", "{p}");
        }
    }
}
