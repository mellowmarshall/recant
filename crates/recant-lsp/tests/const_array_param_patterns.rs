#![doc = "Const array patterns and pattern parameters through the language server protocol."]
#[path = "../src/json.rs"]
mod json;
#[path = "ide/support.rs"]
mod support;
use json::{Json, object};
use support::*;

const URI: &str = "file:///const-array-param-patterns/main.rc";
const SOURCE: &str = "edition \"2027\"\nstruct Point { x: u32, y: u32 }\nconst ROWS: [[u32; 2]; 2] = [[1, 2], [3, 4]]\nconst SUMS: [u32; 2] = [cx + cy for [cx, cy] in ROWS]\nconst fn step(mut sx: u32) -> u32 {\nsx += 1\nsx + 0\n}\nconst fn dot((da, db): (u32, u32), [dc, dd]: [u32; 2]) -> u32 { 0 + da + db + dc + dd }\nconst fn area(Point { x: pw, y: mut ph }: Point, [[qa, qb], _]: [[u32; 2]; 2], tail: u32) -> u32 {\nph += 1\n0 + pw + ph + qa + qb + tail\n}\nconst fn body(arr: [u32; 3], pts: [Point; 2]) -> u32 {\nlet [la, mut lb, _] = arr\nlet [Point { x: lx, .. }, lp] = pts\nlb += 1\nlet mut total: u32 = 0 + la + lb + lx + lp.y\nfor [fx, fy] in ROWS {\ntotal += 0 + fx + fy\n}\ntotal\n}\nconst A = step(1) + dot((1, 2), [3, 4]) + area(Point { x: 1, y: 2 }, ROWS, 7)\nfn main() {}\n";

#[test]
fn array_and_parameter_bindings_resolve_hover_rename_and_stay_clean() {
    recant_syntax::parse_checked(SOURCE).unwrap();
    let mut client = Client::start();
    client.initialize();
    client.open(URI, SOURCE);
    for (name, ty) in [
        ("cx", "u32"),
        ("cy", "u32"),
        ("sx", "u32"),
        ("da", "u32"),
        ("db", "u32"),
        ("dc", "u32"),
        ("dd", "u32"),
        ("pw", "u32"),
        ("ph", "u32"),
        ("qa", "u32"),
        ("qb", "u32"),
        ("la", "u32"),
        ("lb", "u32"),
        ("lx", "u32"),
        ("lp", "Point"),
        ("fx", "u32"),
        ("fy", "u32"),
    ] {
        let offset = SOURCE
            .rfind(&format!("+ {name}"))
            .map(|i| i + 2)
            .or_else(|| SOURCE.find(&format!("{name} + ")))
            .unwrap();
        let hover = client.result("textDocument/hover", at(URI, SOURCE, offset));
        assert!(hover.encode().contains(ty), "{name}: {hover:?}");
        let definition = client.result("textDocument/definition", at(URI, SOURCE, offset));
        let declared = if name.starts_with('c') {
            SOURCE.rfind(name)
        } else {
            SOURCE.find(name)
        }
        .unwrap();
        assert_eq!(
            field(field(&definition, "range"), "start"),
            &position(SOURCE, declared),
            "{name}: {definition:?}"
        );
        let mut params = at(URI, SOURCE, offset);
        put(
            &mut params,
            "context",
            object([("includeDeclaration", Json::Bool(true))]),
        );
        let refs = client.result("textDocument/references", params);
        assert_eq!(
            refs.array().unwrap().len(),
            SOURCE.matches(name).count(),
            "{name}: {refs:?}"
        );
        let renamed = client.result(
            "textDocument/rename",
            rename(URI, SOURCE, offset, "renamed"),
        );
        let changed = apply(SOURCE, field(field(&renamed, "changes"), URI));
        assert!(!changed.contains(name), "{name}: {changed}");
        recant_syntax::parse_checked(&changed)
            .unwrap_or_else(|e| panic!("{name}: {changed}\n{e:?}"));
    }
    assert!(
        client.diagnostics[URI].array().unwrap().is_empty(),
        "{:?}",
        client.diagnostics
    );
    for (call, label, active, parameter) in [
        (
            "step(1",
            "const fn step(mut sx: u32) -> u32",
            0,
            "mut sx: u32",
        ),
        (
            "dot((1, 2), [3",
            "const fn dot((da, db): (u32, u32), [dc, dd]: [u32; 2]) -> u32",
            1,
            "[dc, dd]: [u32; 2]",
        ),
        (
            "area(Point { x: 1, y: 2 }, R",
            "const fn area(Point { x: pw, y: mut ph }: Point, [[qa, qb], _]: [[u32; 2]; 2], tail: u32) -> u32",
            1,
            "[[qa, qb], _]: [[u32; 2]; 2]",
        ),
    ] {
        let offset = SOURCE.rfind(call).unwrap() + call.len();
        let help = client.result("textDocument/signatureHelp", at(URI, SOURCE, offset));
        let signature = &field(&help, "signatures").array().unwrap()[0];
        assert_eq!(field(signature, "label").str(), Some(label), "{help:?}");
        assert_eq!(field(&help, "activeParameter").integer(), Some(active));
        assert_eq!(
            field(
                &field(signature, "parameters").array().unwrap()[active],
                "label"
            )
            .str(),
            Some(parameter),
            "{help:?}"
        );
    }
    let tokens = client.result("textDocument/semanticTokens/full", doc(URI));
    assert!(!field(&tokens, "data").array().unwrap().is_empty());
    let mut params = doc(URI);
    put(
        &mut params,
        "range",
        object([
            ("start", position(SOURCE, 0)),
            ("end", position(SOURCE, SOURCE.len())),
        ]),
    );
    let hints = client.result("textDocument/inlayHint", params);
    let lb = position(SOURCE, SOURCE.find("lb, _]").unwrap() + 2);
    assert!(
        hints
            .array()
            .unwrap()
            .iter()
            .any(|hint| field(hint, "position") == &lb && hint.encode().contains(": u32")),
        "{hints:?}"
    );
    let labels: Vec<_> = hints
        .array()
        .unwrap()
        .iter()
        .filter(|hint| hint.get("kind").and_then(Json::integer) == Some(2))
        .map(|hint| {
            (
                byte(SOURCE, field(hint, "position")),
                field(hint, "label").str().unwrap().to_owned(),
            )
        })
        .collect();
    assert_eq!(
        labels,
        [
            (SOURCE.rfind("step(1").unwrap() + 5, "sx:".to_owned()),
            (SOURCE.rfind("ROWS, 7").unwrap() + 6, "tail:".to_owned()),
        ],
        "{hints:?}"
    );
    let symbols = client.result("textDocument/documentSymbol", doc(URI));
    assert!(!symbols.encode().contains("\"name\":\"_\""));
    let collision = client.request(
        "textDocument/rename",
        rename(URI, SOURCE, SOURCE.find("da, db").unwrap(), "dc"),
    );
    invalid(&collision);
    client.close();
}
