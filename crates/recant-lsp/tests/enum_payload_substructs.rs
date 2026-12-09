#![doc = "Nested sub-struct arguments of enum record payloads and shared-borrow enforcement through the real language server protocol."]
#[allow(dead_code)]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;
use json::Json;
use support::*;

const URI: &str = "file:///enum-payload-substructs/main.rc";
const HEAD: &str = "edition \"2027\"\nstruct Inner { a: u32 }\nstruct Outer { inner: Inner, x: u32 }\nstruct WideInner { x: u64 }\nstruct WideOuter { inner: WideInner, n: u32 }\nstruct Pt { x: u32, y: u32 }\nenum Deep { Off, Wrap(Outer) }\nenum Wide { Off, Wrap(WideOuter) }\nenum Nest { Off, Pair(Pt) }\ng: Deep\ndeeps: [Deep; 2]\nwide: Wide\nnest: Nest\ni: u32\nout: u32\nw: u64\nfn ri(v: &Inner, o: &mut u32) { o += v.a }\nfn bi(v: &mut Inner) { v.a += 1 }\nfn rw(v: &WideInner, o: &mut u64) { o += v.x }\nfn bw(v: &mut WideInner) { v.x += 1 }\nfn bp(v: &mut Pt) { v.x += 1 }\nfn rd(v: &Pt, o: &mut u32) { o += v.x }\n";
const BODY: &str = "fn pd(d: &mut Deep) { match d { Deep::Wrap(o) => { cant bi(&mut o.inner) }, Deep::Off => {} } }\nfn pr(ds: &[Deep; 2], k: &u32, o2: &mut u32) { match ds[k] { Deep::Wrap(o) => { cant ri(&o.inner, &mut o2) }, Deep::Off => {} } }\nfn pn(n: &mut Nest) { if let Nest::Pair(p) = n { cant bp(&mut p) } }\nfn main() {\n  match g { Deep::Wrap(o) => { cant bi(&mut o.inner); cant ri(&o.inner, &mut out) }, Deep::Off => {} }\n  match deeps[i] { Deep::Wrap(o) => { cant bi(&mut o.inner); cant ri(&o.inner, &mut out) }, Deep::Off => {} }\n  match wide { Wide::Wrap(o) => { cant bw(&mut o.inner); cant rw(&o.inner, &mut w) }, Wide::Off => {} }\n  with { let d: Deep = g } do { match d { Deep::Wrap(o) => { cant ri(&o.inner, &mut out) }, Deep::Off => {} } }\n  cant pd(&mut g)\n  cant pr(&deeps, &i, &mut out)\n  cant pn(&mut nest)\n}\n";

fn diagnostics(client: &mut Client, uri: &str, text: &str) -> String {
    client.open(uri, text);
    let _ = client.result("textDocument/documentSymbol", doc(uri));
    client.diagnostics.get(uri).map(Json::encode).unwrap()
}

fn hidden(shown: &str, context: &str) {
    assert!(
        !shown.contains('$') && !shown.contains("__") && !shown.contains("payload_"),
        "{context}: {shown}"
    );
}

#[test]
fn enum_payload_substructs_lsp_reports_no_diagnostics_on_valid_source() {
    let source = format!("{HEAD}{BODY}");
    recant_syntax::parse_checked(&source).unwrap();
    let mut client = Client::start();
    client.initialize();
    assert_eq!(diagnostics(&mut client, URI, &source), "[]");
    for (n, proc) in [
        "fn f(n: &Nest, o2: &mut u32) { match n { Nest::Pair(p) => { cant rd(&p, &mut o2) }, Nest::Off => {} } }",
        "fn f(d: &Deep, o2: &mut u32) { match d { Deep::Wrap(o) => { cant ri(&o.inner, &mut o2) }, Deep::Off => {} } }",
        "fn f(x: &mut Wide) { match x { Wide::Wrap(o) => { cant bw(&mut o.inner) }, Wide::Off => {} } }",
    ]
    .into_iter()
    .enumerate()
    {
        let uri = format!("file:///enum-payload-substructs/good-{n}.rc");
        let text = format!("{HEAD}{proc}\n{BODY}");
        assert_eq!(diagnostics(&mut client, &uri, &text), "[]", "{proc}");
    }
    client.close();
}

#[test]
fn enum_payload_substructs_lsp_reports_clean_diagnostics_on_invalid_calls() {
    let mut client = Client::start();
    client.initialize();
    for (n, (proc, code, says)) in [
        (
            "fn f(n: &Nest) { match n { Nest::Pair(p) => { cant bp(&mut p) }, Nest::Off => {} } }",
            "R-CHG-009",
            "cannot pass shared borrow `p`",
        ),
        (
            "fn f(d: &Deep) { match d { Deep::Wrap(o) => { cant bi(&mut o.inner) }, Deep::Off => {} } }",
            "R-CHG-009",
            "cannot pass shared borrow `o.inner`",
        ),
        (
            "fn f(ds: &[Deep; 2], k: &u32) { match ds[k] { Deep::Wrap(o) => { cant bi(&mut o.inner) }, Deep::Off => {} } }",
            "R-CHG-009",
            "shared array borrow",
        ),
        (
            "fn f() { with { let d: Deep = g } do { match d { Deep::Wrap(o) => { cant bi(&mut o.inner) }, Deep::Off => {} } } }",
            "R-WF-028",
            "writes local `d.p0`",
        ),
        (
            "fn f() { with { let ds: [Deep; 2] = deeps } do { match ds[i] { Deep::Wrap(o) => { cant bi(&mut o.inner) }, Deep::Off => {} } } }",
            "R-WF-028",
            "writes local `ds.p0`",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let uri = format!("file:///enum-payload-substructs/bad-{n}.rc");
        let text = format!("{HEAD}{proc}\n{BODY}");
        let shown = diagnostics(&mut client, &uri, &text);
        assert!(shown.contains(code), "{proc}: {shown}");
        assert!(shown.contains(says), "{proc}: {shown}");
        hidden(&shown, proc);
    }
    client.close();
}
