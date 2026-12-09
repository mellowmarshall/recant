#![doc = "Indexed unit-enum contracts, parameter shadowing and read-only indexed `match` in `with` through the real language server protocol."]
#[allow(dead_code)]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;
use json::Json;
use support::*;

const URI: &str = "file:///contract-indexed-enums/main.rc";
const SOURCE: &str = "edition \"2027\"\nenum Mode { A, B }\nenum Other { X, Y }\nenum Tagged { Off, On(u32) }\nstruct Inner { mode: Mode }\nstruct Cfg { mode: Mode, inner: Inner, n: u32 }\nconst M: (Mode, u8) = (Mode::B, 1)\nmodes: [Mode; 4]\ncfgs: [Cfg; 2]\ntagged: [Tagged; 4]\nmv: Mode\ni: u32\nout: u32\nw64: u64\nfn flip(ms: &mut [Mode; 4], k: &u32)\n  requires ms[k] == Mode::A && ms[0] != M.0\n  ensures ms[k] == Mode::B && ms[k] != old(ms[k])\n{ retag ms[k]: Mode::A -> Mode::B }\nfn count(cs: &mut [Cfg; 2], k: &u32)\n  requires cs[k].mode == Mode::B && cs[k].inner.mode == Mode::A\n  ensures cs[k].mode == old(cs[k].mode) && cs[k].inner.mode == old(cs[k].inner.mode)\n{ cs[k].n += 1 }\nfn bump(v: &mut u32) { v += 1 }\nfn inspect(s: &[Tagged; 4], k: &u32, o: &mut u32) { match s[k] { Tagged::On(v) => { o += v }, Tagged::Off => {} } }\nfn main()\n  requires modes[i] == Mode::A && modes[0] != M.0 && modes[i] == modes[0] && modes[i] == mv\n  requires cfgs[i].mode == Mode::B && cfgs[i].inner.mode == Mode::A && w64 == 1\n  ensures modes[i] != old(modes[i]) && old(modes[i]) == Mode::A\n  ensures cfgs[i].mode == old(cfgs[i].mode) && cfgs[i].inner.mode == old(cfgs[i].inner.mode)\n{\n  cant flip(&mut modes, &i)\n  cant count(&mut cfgs, &i)\n  with { let s: [Tagged; 4] = tagged } do {\n    match s[i] { Tagged::On(v) => { out += v }, Tagged::Off => {} }\n    if let Tagged::On(v) = s[0] { out ^= v }\n    cant inspect(&s, &i, &mut out)\n    with { let r: [Mode; 4] = modes } do {\n      local k: u32 = 0 {\n        from k == 0 invariant r[i] == Mode::B && r[0] == modes[0] { out += 1 } loop { k += 1 } until k == 3\n      } delocal k = 3\n    }\n  }\n}\n";

fn diagnostics(client: &mut Client, uri: &str, text: &str) -> String {
    client.open(uri, text);
    let _ = client.result("textDocument/documentSymbol", doc(uri));
    client.diagnostics.get(uri).map(Json::encode).unwrap()
}

fn with_clause(clause: &str) -> String {
    SOURCE.replace("fn main()\n", &format!("fn main()\n  {clause}\n"))
}

fn with_body(statement: &str) -> String {
    SOURCE.replace(
        "    cant inspect(&s, &i, &mut out)\n",
        &format!("    {statement}\n"),
    )
}

fn hidden(shown: &str, context: &str) {
    assert!(
        !shown.contains("$indexed") && !shown.contains("$local") && !shown.contains("__"),
        "{context}: {shown}"
    );
}

#[test]
fn contract_indexed_enums_lsp_reports_no_diagnostics_on_valid_source() {
    recant_syntax::parse_checked(SOURCE).unwrap();
    let mut client = Client::start();
    client.initialize();
    assert_eq!(diagnostics(&mut client, URI, SOURCE), "[]");
    let symbols = client.result("textDocument/documentSymbol", doc(URI));
    assert!(
        symbols.encode().contains("\"name\":\"modes\""),
        "{symbols:?}"
    );
    for (anchor, token) in [
        ("requires modes[i] == Mode::A", "modes"),
        ("requires cfgs[i].mode", "cfgs"),
        ("old(modes[i]) == Mode::A", "modes"),
        ("requires ms[k] == Mode::A", "ms"),
        ("match s[i]", "s[i]"),
    ] {
        let start = SOURCE.find(anchor).unwrap();
        let offset = start + SOURCE[start..].find(token).unwrap();
        let hover = client.result("textDocument/hover", at(URI, SOURCE, offset));
        assert!(
            hover.encode().contains("contents"),
            "{anchor} {token}: {hover:?}"
        );
    }
    for (n, statement) in [
        "match s[i] { Tagged::On(v) => { out += v }, Tagged::Off => {} }; i += 1",
        "if let Tagged::On(v) = s[i] { out += v }",
        "for k in 0..4 { match s[k] { Tagged::On(v) => { out += v }, Tagged::Off => {} } }",
    ]
    .into_iter()
    .enumerate()
    {
        let uri = format!("file:///contract-indexed-enums/good-{n}.rc");
        let shown = diagnostics(&mut client, &uri, &with_body(statement));
        assert_eq!(shown, "[]", "{statement}");
    }
    client.close();
}

#[test]
fn contract_indexed_enums_lsp_reports_clean_diagnostics_on_invalid_contracts() {
    let mut client = Client::start();
    client.initialize();
    for (n, (clause, code, says)) in [
        (
            "requires modes[i] == Other::X",
            "R-WF-027",
            "cannot compare enum `Mode` with enum `Other`",
        ),
        (
            "requires modes[i] == 1",
            "R-WF-027",
            "cannot compare enum `Mode` with a value that is not a `Mode`",
        ),
        (
            "requires w64 == modes[i]",
            "R-WF-027",
            "cannot compare enum `Mode` with a value that is not a `Mode`",
        ),
        (
            "requires modes[i] < Mode::B",
            "R-WF-027",
            "enum `Mode` values support only `==` and `!=`",
        ),
        (
            "requires modes[i]",
            "R-WF-027",
            "expected a scalar value, found enum `Mode`",
        ),
        (
            "ensures old(modes[i]) == 1",
            "R-WF-027",
            "cannot compare enum `Mode` with a value that is not a `Mode`",
        ),
        (
            "ensures old(cfgs[i].inner.mode) + 1 == 2",
            "R-WF-027",
            "enum `Mode` values support only `==` and `!=`",
        ),
        (
            "requires modes[mv] == Mode::B",
            "R-WF-027",
            "expected a scalar value, found enum `Mode`",
        ),
        (
            "requires tagged[i] == Tagged::Off",
            "R-WF-016",
            "`tagged` is a struct",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let uri = format!("file:///contract-indexed-enums/bad-{n}.rc");
        let shown = diagnostics(&mut client, &uri, &with_clause(clause));
        assert!(shown.contains(code), "{clause}: {shown}");
        assert!(shown.contains(says), "{clause}: {shown}");
        hidden(&shown, clause);
    }
    client.close();
}

#[test]
fn contract_indexed_enums_lsp_reports_only_the_shadow_and_the_scope() {
    let mut client = Client::start();
    client.initialize();
    for (n, (proc, code)) in [
        (
            "fn f(mv: &mut u32) requires mv == 1 { mv += 1 }",
            "R-WF-007",
        ),
        (
            "fn f(modes: &[u32; 4]) requires modes[0] == 1 {}",
            "R-WF-007",
        ),
        ("fn f(e: &Mode) requires e == modes[0] {}", "R-WF-021"),
        (
            "fn f(e: &Mode) ensures e == old(cfgs[0].mode) {}",
            "R-WF-021",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let uri = format!("file:///contract-indexed-enums/shadow-{n}.rc");
        let text = SOURCE.replace("fn main()\n", &format!("{proc}\nfn main()\n"));
        let shown = diagnostics(&mut client, &uri, &text);
        assert!(shown.contains(code), "{proc}: {shown}");
        assert!(!shown.contains("R-WF-027"), "{proc}: {shown}");
        hidden(&shown, proc);
    }
    client.close();
}

#[test]
fn contract_indexed_enums_lsp_refuses_a_mutating_match_in_a_with_body() {
    let mut client = Client::start();
    client.initialize();
    for (n, (statement, says)) in [
        (
            "match s[i] { Tagged::On(v) => { v += 1 }, Tagged::Off => {} }",
            "writes local `s.p0`",
        ),
        (
            "if let Tagged::On(v) = s[i] { cant bump(&mut v) }",
            "writes local `s.p0`",
        ),
        (
            "match s[i] { Tagged::On(v) => { i += 1 }, Tagged::Off => {} }",
            "writes local `s.tag`",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let uri = format!("file:///contract-indexed-enums/with-{n}.rc");
        let shown = diagnostics(&mut client, &uri, &with_body(statement));
        assert!(shown.contains("R-WF-028"), "{statement}: {shown}");
        assert!(shown.contains(says), "{statement}: {shown}");
        hidden(&shown, statement);
    }
    client.close();
}
