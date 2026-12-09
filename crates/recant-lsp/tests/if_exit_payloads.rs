#![doc = "Enum payload writes in omitted `fi`, arm guards and imported modules through the real language server protocol (#1605)."]
#[allow(dead_code)]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;
use json::Json;
use support::*;

const HEAD: &str = "edition \"2027\"\nstruct Pt { x: u32, y: u32 }\nstruct WideInner { x: u64 }\nenum Nest { Off, Pair(Pt) }\nenum Tagged { Off, On(u32) }\nnest: Nest\nnests: [Nest; 2]\nts: [Tagged; 2]\ni: u32\nout: u32\nfn rd(v: &Pt, o: &mut u32) { o += v.x }\nfn bp(v: &mut Pt) { v.x += 1 }\nfn tw(v: &mut Pt) { cant bp(&mut v) }\nfn bw(v: &mut WideInner) { v.x += 1 }\n";

const LIB: &str = "edition \"2027\"\nstruct Pt { x: u32, y: u32 }\nenum Nest { Off, Pair(Pt) }\nfn bp(v: &mut Pt) { v.x += 1 }\nfn rd(v: &Pt, o: &mut u32) { o += v.x }\n";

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
fn if_exit_payloads_lsp_reports_no_diagnostics_on_read_only_conditions() {
    let mut client = Client::start();
    client.initialize();
    for (n, body) in [
        "fn main() { match nests[i] { Nest::Pair(p) => { if p.x == 1 { cant rd(&p, &mut out) } }, Nest::Off => {} } }",
        "fn main() { match nests[i] { Nest::Pair(p) if p.x == 1 => { cant rd(&p, &mut out) }, Nest::Pair(p) => {}, Nest::Off => {} } }",
        "fn f(n: &Nest, o: &mut u32) { match n { Nest::Pair(p) => { if p.x == 1 { cant rd(&p, &mut o) } }, Nest::Off => {} } }\nfn main() { cant f(&nest, &mut out) }",
    ]
    .into_iter()
    .enumerate()
    {
        let uri = format!("file:///if-exit-payloads/good-{n}.rc");
        let text = format!("{HEAD}{body}\n");
        recant_syntax::parse_checked(&text).unwrap();
        assert_eq!(diagnostics(&mut client, &uri, &text), "[]", "{body}");
    }
    client.close();
}

#[test]
fn if_exit_payloads_lsp_reports_clean_condition_writes() {
    let mut client = Client::start();
    client.initialize();
    for (n, (body, code, says)) in [
        (
            "fn main() { match nests[i] { Nest::Pair(p) => { if p.x == 1 { cant tw(&mut p) } }, Nest::Off => {} } }",
            "R-WF-026",
            "`nests.p0` is modified",
        ),
        (
            "fn main() { match ts[i] { Tagged::On(v) if v > 3 => { v += 1 }, Tagged::On(v) => {}, Tagged::Off => {} } }",
            "R-WF-026",
            "`ts.p0` is modified",
        ),
        (
            "fn f(w: &mut WideInner) { if w.x == 1 { cant bw(&mut w) } }\nfn main() {}",
            "R-WF-026",
            "`w.x` is modified",
        ),
        (
            "fn f(n: &mut Nest) { match n { Nest::Pair(p) => { for k in 0..p.x { cant bp(&mut p) } }, Nest::Off => {} } }\nfn main() {}",
            "R-WF-010",
            "must not write",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let uri = format!("file:///if-exit-payloads/bad-{n}.rc");
        let text = format!("{HEAD}{body}\n");
        let shown = diagnostics(&mut client, &uri, &text);
        assert!(shown.contains(code), "{body}: {shown}");
        assert!(shown.contains(says), "{body}: {shown}");
        hidden(&shown, body);
    }
    client.close();
}

#[test]
fn if_exit_payloads_lsp_reports_imported_module_payload_writes() {
    let mut client = Client::start();
    client.initialize();
    client.open("file:///if-exit-payloads-imports/lib.rc", LIB);
    for (n, (module, main, code)) in [
        (
            "fn f(n: &mut Nest) { match n { Nest::Pair(p) => { if p.x == 1 { cant bp(&mut p) } }, Nest::Off => {} } }",
            "fn main() { cant f(&mut na) }",
            "R-WF-026",
        ),
        (
            "fn f(n: &Nest) { match n { Nest::Pair(p) => { cant bp(&mut p) }, Nest::Off => {} } }",
            "fn main() { cant f(&na) }",
            "R-CHG-009",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let lib = format!("file:///if-exit-payloads-imports/bad{n}.rc");
        client.open(
            &lib,
            &format!("edition \"2027\"\nimport \"lib.rc\"\n{module}\n"),
        );
        let uri = format!("file:///if-exit-payloads-imports/main{n}.rc");
        let text = format!(
            "edition \"2027\"\nimport \"lib.rc\"\nimport \"bad{n}.rc\"\nna: Nest\n{main}\n"
        );
        let shown = diagnostics(&mut client, &uri, &text);
        assert!(shown.contains(code), "{module}: {shown}");
        assert!(shown.contains(&format!("bad{n}.rc")), "{module}: {shown}");
        hidden(&shown, module);
    }
    let good = "file:///if-exit-payloads-imports/good.rc";
    client.open(
        good,
        "edition \"2027\"\nimport \"lib.rc\"\nfn g(n: &mut Nest) { match n { Nest::Pair(p) => { cant bp(&mut p) }, Nest::Off => {} } }\n",
    );
    let text = "edition \"2027\"\nimport \"lib.rc\"\nimport \"good.rc\"\nna: Nest\nfn main() { cant g(&mut na) }\n";
    let shown = diagnostics(
        &mut client,
        "file:///if-exit-payloads-imports/main-good.rc",
        text,
    );
    assert_eq!(shown, "[]", "{shown}");
    client.close();
}
