#![doc = "Runtime unit-enum places in contract clauses through the real language server protocol."]
#[path = "../src/json.rs"]
mod json;
#[path = "ide/support.rs"]
mod support;
use json::{Json, object};
use support::*;

const URI: &str = "file:///contract-enums/main.rc";
const SOURCE: &str = "edition \"2027\"\nenum Mode { A, B }\nenum Other { X, Y }\nstruct Inner { mode: Mode }\nstruct Cfg { mode: Mode, inner: Inner, n: u32 }\nconst M: (Mode, u8) = (Mode::B, 1)\nmv: Mode\ncfg: Cfg\nacc: u32\nfn step(e: &mut Mode)\n  requires e == Mode::A && e != M.0\n  ensures e == Mode::B && e != old(e)\n{ retag e: Mode::A -> Mode::B }\nfn step_cfg(c: &mut Cfg)\n  requires c.mode == Mode::A && c.inner.mode == Mode::A\n  ensures c.mode == old(c.mode) && c.inner.mode == old(c.inner.mode)\n{ c.n += 1 }\nfn main()\n  requires mv == Mode::A && cfg.mode == Mode::A && cfg.inner.mode == Mode::A\n  ensures mv != old(mv) && old(mv) == Mode::A && mv == M.0\n  ensures cfg.mode == old(cfg.mode) && cfg.inner.mode == old(cfg.inner.mode)\n{\n  cant step(&mut mv)\n  cant step_cfg(&mut cfg)\n  with { let seen = mv } do {\n    local i: u32 = 0 {\n      from i == 0 invariant seen == Mode::B invariant cfg.mode == Mode::A && mv == seen { acc += 1 } loop { i += 1 } until i == 3\n    } delocal i = 3\n  }\n}\n";

fn after(anchor: &str, token: &str) -> usize {
    let start = SOURCE.find(anchor).unwrap();
    start + SOURCE[start..].find(token).unwrap()
}

fn diagnostics(client: &mut Client, uri: &str, clause: &str) -> String {
    let text = SOURCE.replace("fn main()\n", &format!("fn main()\n  {clause}\n"));
    client.open(uri, &text);
    let _ = client.result("textDocument/documentSymbol", doc(uri));
    client.diagnostics.get(uri).map(Json::encode).unwrap()
}

#[test]
fn contract_enums_lsp_clean_diagnostics_hover_definition_references() {
    recant_syntax::parse_checked(SOURCE).unwrap();
    let mut client = Client::start();
    client.initialize();
    client.open(URI, SOURCE);
    let symbols = client.result("textDocument/documentSymbol", doc(URI));
    assert!(symbols.encode().contains("\"name\":\"mv\""), "{symbols:?}");
    assert_eq!(
        client.diagnostics.get(URI).map(Json::encode).as_deref(),
        Some("[]")
    );
    for (anchor, token, declared) in [
        ("requires mv == Mode::A", "mv", "mv: Mode"),
        ("requires mv == Mode::A", "Mode", "enum Mode"),
        ("requires mv == Mode::A", "A", "A, B }"),
        ("requires mv == Mode::A", "cfg", "cfg: Cfg"),
        (
            "cfg.mode == Mode::A && cfg.inner",
            "mode",
            "mode: Mode, inner",
        ),
        ("&& cfg.inner.mode == Mode::A\n", "inner", "inner: Inner"),
        ("&& cfg.inner.mode == Mode::A\n", "mode", "mode: Mode }"),
        ("ensures mv != old(mv)", "mv", "mv: Mode"),
        ("!= old(mv) && old(mv)", "mv", "mv: Mode"),
        ("&& old(mv) == Mode::A && mv == M.0", "mv", "mv: Mode"),
        ("&& mv == M.0", "M.0", "M: (Mode, u8)"),
        ("== old(cfg.mode) && cfg.inner", "cfg", "cfg: Cfg"),
        ("== old(cfg.mode) && cfg.inner", "mode", "mode: Mode, inner"),
        ("== old(cfg.inner.mode)", "mode", "mode: Mode }"),
        ("e == Mode::A && e != M.0", "e", "e: &mut Mode"),
        ("&& e != old(e)", "e)", "e: &mut Mode"),
        ("requires c.mode", "c", "c: &mut Cfg"),
        ("requires c.mode", "mode", "mode: Mode, inner"),
        ("== old(c.inner.mode)", "mode", "mode: Mode }"),
        ("invariant seen == Mode::B", "seen", "seen = mv"),
        ("invariant seen == Mode::B", "Mode", "enum Mode"),
        ("invariant cfg.mode", "mode", "mode: Mode, inner"),
        ("&& mv == seen", "mv", "mv: Mode"),
        ("&& mv == seen", "seen", "seen = mv"),
    ] {
        let offset = after(anchor, token);
        let name = token.trim_end_matches([')', '0', '.']);
        let hover = client.result("textDocument/hover", at(URI, SOURCE, offset));
        assert!(
            hover.encode().contains("contents"),
            "{anchor} {token}: {hover:?}"
        );
        let definition = client.result("textDocument/definition", at(URI, SOURCE, offset));
        let range = field(
            definition
                .array()
                .and_then(|a| a.first())
                .unwrap_or(&definition),
            "range",
        );
        let start = byte(SOURCE, field(range, "start"));
        let expected = SOURCE.find(declared).unwrap() + declared.find(name).unwrap();
        assert_eq!(start, expected, "{anchor} {token}: {definition:?}");
        let mut params = at(URI, SOURCE, offset);
        put(
            &mut params,
            "context",
            object([("includeDeclaration", Json::Bool(true))]),
        );
        let references = client.result("textDocument/references", params);
        let found = references.array().unwrap();
        assert!(found.len() >= 2, "{anchor} {token}: {references:?}");
        assert!(
            found
                .iter()
                .any(|r| byte(SOURCE, field(field(r, "range"), "start")) == offset),
            "{anchor} {token}: {references:?}"
        );
    }
    for (anchor, token, says) in [
        ("requires mv == Mode::A", "mv", "Mode"),
        ("ensures mv != old(mv)", "mv)", "Mode"),
        ("cfg.mode == Mode::A && cfg.inner", "mode", "Mode"),
        ("e == Mode::A && e != M.0", "e", "Mode"),
        ("invariant seen == Mode::B", "seen", "seen"),
    ] {
        let offset = after(anchor, token);
        let hover = client.result("textDocument/hover", at(URI, SOURCE, offset));
        assert!(hover.encode().contains(says), "{anchor} {token}: {hover:?}");
    }
    let offset = after("requires mv == Mode::A", "mv");
    let renamed = client.result("textDocument/rename", rename(URI, SOURCE, offset, "state"));
    let changed = apply(SOURCE, field(field(&renamed, "changes"), URI));
    assert_eq!(
        changed.matches("state").count(),
        SOURCE.matches("mv").count(),
        "{changed}"
    );
    assert!(!changed.contains("mv"), "{changed}");
    recant_syntax::parse_checked(&changed).unwrap();
    let collision = client.request("textDocument/rename", rename(URI, SOURCE, offset, "cfg"));
    invalid(&collision);
    let tokens = client.result("textDocument/semanticTokens/full", doc(URI));
    assert!(!field(&tokens, "data").array().unwrap().is_empty());
    client.close();
}

#[test]
fn contract_enums_lsp_reports_clean_diagnostics_on_invalid_contracts() {
    let mut client = Client::start();
    client.initialize();
    for (n, (clause, code, says)) in [
        (
            "requires mv == Other::X",
            "R-WF-027",
            "cannot compare enum `Mode` with enum `Other`",
        ),
        (
            "requires mv == 1",
            "R-WF-027",
            "cannot compare enum `Mode` with a value that is not a `Mode`",
        ),
        (
            "requires mv < Mode::B",
            "R-WF-027",
            "enum `Mode` values support only `==` and `!=`",
        ),
        (
            "requires mv",
            "R-WF-027",
            "expected a scalar value, found enum `Mode`",
        ),
        (
            "ensures old(mv) == 1",
            "R-WF-027",
            "cannot compare enum `Mode` with a value that is not a `Mode`",
        ),
        (
            "ensures old(cfg.inner.mode) + 1 == 2",
            "R-WF-027",
            "enum `Mode` values support only `==` and `!=`",
        ),
        (
            "requires old(mv) == Mode::A",
            "R-WF-023",
            "`old` in a `requires` clause",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let uri = format!("file:///contract-enums/bad-{n}.rc");
        let shown = diagnostics(&mut client, &uri, clause);
        assert!(shown.contains(code), "{clause}: {shown}");
        assert!(shown.contains(says), "{clause}: {shown}");
        assert!(
            !shown.contains("$local") && !shown.contains("__"),
            "{clause}: {shown}"
        );
    }
    client.close();
}
