#![doc = "Indexed unit-enum reads and indexed field projections through the language server protocol."]
#[path = "../src/json.rs"]
mod json;
#[allow(dead_code)]
#[path = "ide/support.rs"]
mod support;
use json::Json;
use support::*;

const URI: &str = "file:///indexed-enum-reads/main.rc";
const SOURCE: &str = "edition \"2027\"\nenum Mode { A, B }\nenum Tagged { Off, On(u32) }\nstruct Inner { w: u64, ok: bool }\nstruct Cfg { mode: Mode, inner: Inner }\nout: u32\ni: u32\nsi: secret u32\nsout: secret u32\nbig: u64\nmodes: [Mode; 4]\nsmodes: secret [Mode; 4]\nstagged: secret [Tagged; 4]\ncfgs: [Cfg; 4]\nscfgs: secret [Cfg; 4]\nfn main() {\n  if modes[i] == Mode::B { out += 1 }\n  if cfgs[i].mode == Mode::B { out += 2 }\n  with { let e: Mode = cfgs[i].mode } do { if e == Mode::A { out += 4 } }\n  with { let inner: Inner = cfgs[i].inner } do { big += inner.w }\n  with { let s = modes[i] } do { if s != Mode::A { out += 8 } }\n}\n";

#[test]
fn indexed_enum_reads_lsp_surfaces() {
    recant_syntax::parse_checked(SOURCE).unwrap();
    let mut client = Client::start();
    client.initialize();
    client.open(URI, SOURCE);
    for (place, skip, declared, note) in [
        (
            "modes[i] == Mode::B",
            0,
            "modes: [Mode; 4]",
            "**array · Mode**\n\n```recant\nmodes: [Mode; 4]\n```",
        ),
        (
            "cfgs[i].mode == Mode::B",
            0,
            "cfgs: [Cfg; 4]",
            "**array · Cfg**\n\n```recant\ncfgs: [Cfg; 4]\n```",
        ),
        (
            "cfgs[i].mode == Mode::B",
            8,
            "mode: Mode,",
            "**field · Mode**\n\n```recant\nmode: Mode\n```",
        ),
        (
            "modes[i] == Mode::B",
            12,
            "Mode { A, B }",
            "**enum**\n\n```recant\nenum Mode { A, B }\n```",
        ),
        (
            "modes[i] == Mode::B",
            18,
            "B }\nenum Tagged",
            "**variant**\n\n```recant\nB\n```",
        ),
        (
            "= cfgs[i].mode }",
            10,
            "mode: Mode,",
            "**field · Mode**\n\n```recant\nmode: Mode\n```",
        ),
        (
            "e == Mode::A",
            0,
            "e: Mode = cfgs",
            "**variable · Mode**\n\n```recant\nlet e: Mode\n```",
        ),
        (
            "= cfgs[i].inner }",
            2,
            "cfgs: [Cfg; 4]",
            "**array · Cfg**\n\n```recant\ncfgs: [Cfg; 4]\n```",
        ),
        (
            "= cfgs[i].inner }",
            10,
            "inner: Inner }",
            "**field · Inner**\n\n```recant\ninner: Inner\n```",
        ),
        (
            "inner.w }",
            0,
            "inner: Inner = cfgs",
            "**variable · Inner**\n\n```recant\nlet inner: Inner\n```",
        ),
        (
            "inner.w }",
            6,
            "w: u64",
            "**field · u64**\n\n```recant\nw: u64\n```",
        ),
        (
            "= modes[i] }",
            2,
            "modes: [Mode; 4]",
            "**array · Mode**\n\n```recant\nmodes: [Mode; 4]\n```",
        ),
        (
            "s != Mode::A",
            0,
            "s = modes[i]",
            "**variable · Mode**\n\n```recant\nlet s\n```",
        ),
    ] {
        let offset = SOURCE.find(place).unwrap() + skip;
        let hover = client.result("textDocument/hover", at(URI, SOURCE, offset));
        let text = field(field(&hover, "contents"), "value").str().unwrap();
        assert!(text.starts_with(note), "{place}+{skip}: {text}");
        let definition = client.result("textDocument/definition", at(URI, SOURCE, offset));
        assert_eq!(
            field(field(&definition, "range"), "start"),
            &position(SOURCE, SOURCE.find(declared).unwrap()),
            "{place}+{skip}"
        );
    }
    for (place, skip, labels) in [
        ("cfgs[i].mode == Mode::B", 8, &["mode", "inner"][..]),
        ("= cfgs[i].inner }", 10, &["mode", "inner"]),
        ("inner.w }", 6, &["w", "ok"]),
        ("modes[i] == Mode::B", 18, &["A", "B"]),
    ] {
        let offset = SOURCE.find(place).unwrap() + skip;
        let completion = client.result("textDocument/completion", at(URI, SOURCE, offset));
        for label in labels {
            assert!(
                completion
                    .encode()
                    .contains(&format!("\"label\":\"{label}\"")),
                "{place}+{skip}: {completion:?}"
            );
        }
    }
    assert_eq!(client.diagnostics[URI], Json::Array(vec![]));
    client.close();
}

#[test]
fn indexed_enum_reads_lsp_diagnostics() {
    let mut client = Client::start();
    client.initialize();
    for (index, (body, code, message)) in [
        (
            "if modes[i] == Tagged::Off { out += 1 }",
            "R-WF-027",
            "cannot compare enum `Mode` with enum `Tagged`",
        ),
        (
            "if modes[i] == 1 { out += 1 }",
            "R-WF-027",
            "cannot compare enum `Mode` with a value that is not a `Mode`",
        ),
        (
            "with { let e: Inner = cfgs[i].mode } do { out += 1 }",
            "R-WF-027",
            "composite initializer requires an exact matching type, fields, and shape",
        ),
        (
            "if modes[si] == Mode::B { out += 1 }",
            "R-SEC-002",
            "the address of an array element reads secret `si`",
        ),
        (
            "if smodes[i] == Mode::B { out += 1 }",
            "R-SEC-001",
            "the condition of this `if` reads secret `smodes`",
        ),
        (
            "if scfgs[i].mode == Mode::B { out += 1 }",
            "R-SEC-001",
            "the condition of this `if` reads secret `scfgs.mode`",
        ),
        (
            "with { let e = smodes[i] } do { out += 1 }",
            "R-SEC-004",
            "this `let` writes public `e` from secret `smodes`",
        ),
        (
            "with { let e: Mode = scfgs[i].mode } do { out += 1 }",
            "R-SEC-004",
            "this composite local writes public `e` from secret `scfgs.mode.tag`",
        ),
        (
            "match smodes[i] { Mode::A => {}, Mode::B => { sout += 1 } }",
            "R-SEC-001",
            "the tag of this match reads secret `smodes.tag`",
        ),
        (
            "if let Tagged::On(v) = stagged[i] { sout += v }",
            "R-SEC-001",
            "the tag of this match reads secret `stagged.tag`",
        ),
        (
            "with { let e = modes[i] } do { modes[0].tag += 1 }",
            "R-WF-028",
            "writes `modes.tag`, which its setup reads",
        ),
        (
            "with { let e: Mode = cfgs[i].mode } do { i += 1 }",
            "R-WF-028",
            "writes `i`, which its setup reads",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let uri = format!("file:///indexed-enum-reads/bad{index}.rc");
        let source = SOURCE.replace("fn main() {\n", &format!("fn main() {{\n  {body}\n"));
        client.open(&uri, &source);
        client.result("textDocument/hover", at(&uri, &source, 0));
        let found = client.diagnostics[&uri].array().unwrap();
        assert_eq!(found.len(), 1, "{body}: {found:?}");
        assert_eq!(field(&found[0], "code").str(), Some(code), "{body}");
        let text = field(&found[0], "message").str().unwrap();
        assert!(text.contains(message), "{body}: {text}");
        assert!(!text.contains('$'), "{body}: {text}");
        assert!(!text.contains("__"), "{body}: {text}");
    }
    client.close();
}
