#![doc = "LSP hover, definition, symbols, completion, semantic tokens, and diagnostics for Edition 2027 traits and type generics."]

use crate::json::Json;
use crate::protocol::{at, doc, field, file_uri};
use crate::queries::started;
use std::path::Path;

#[test]
fn generics_and_traits_stdio_navigation_hover_tokens_and_diagnostics() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../spec/lang/ed2027/generics_and_traits.rc")
        .canonicalize()
        .unwrap();
    let uri = file_uri(&path);
    let src = std::fs::read_to_string(&path).unwrap();
    let mut client = started();
    client.open(&uri, &src);

    let syms = client.result("textDocument/documentSymbol", doc(&uri));
    assert_eq!(client.diagnostics[&uri], Json::Array(vec![]));
    let sym_text = syms.encode();
    for want in [
        r#""name":"Step""#,
        r#""name":"Pair""#,
        r#""name":"Block""#,
        r#""name":"Choice""#,
        r#""name":"impl Step for AddStep""#,
        r#""name":"impl Pair""#,
    ] {
        assert!(sym_text.contains(want), "{want}: {sym_text}");
    }

    let trait_kw = src.find("trait Step").unwrap() + 1;
    let kw_hover = client
        .result("textDocument/hover", at(&uri, &src, trait_kw))
        .encode();
    assert!(kw_hover.contains("trait"), "{kw_hover}");

    let impl_step = src.find("impl Step for AddStep").unwrap() + 6;
    let def_impl = client
        .result("textDocument/definition", at(&uri, &src, impl_step))
        .encode();
    assert!(def_impl.contains("range"), "{def_impl}");
    let hover_impl = client
        .result("textDocument/hover", at(&uri, &src, impl_step))
        .encode();
    assert!(hover_impl.contains("trait"), "{hover_impl}");

    let bound_step = src.find("<T: Step>").unwrap() + 5;
    let def_bound = client
        .result("textDocument/definition", at(&uri, &src, bound_step))
        .encode();
    assert!(def_bound.contains("range"), "{def_bound}");

    let tokens = client.result("textDocument/semanticTokens/full", doc(&uri));
    let data = field(&tokens, "data").array().unwrap();
    assert!(!data.is_empty());

    let comp_off = src.find("fn exercise()").unwrap();
    let comp = client.result("textDocument/completion", at(&uri, &src, comp_off));
    let items = comp.array().unwrap();
    assert!(
        items
            .iter()
            .any(|x| field(x, "label").str() == Some("trait")),
        "edition 2027 completion should offer `trait`"
    );
    assert!(
        items
            .iter()
            .any(|x| field(x, "label").str() == Some("Step")),
        "completion should offer `Step`"
    );

    let broken = src.replace("impl Step for XorStep", "impl Step for Pair<u64>");
    client.did_change(&uri, 2, &broken);
    client.result("textDocument/documentSymbol", doc(&uri));
    assert!(
        client.diagnostics[&uri].encode().contains("R-GEN-003"),
        "{:?}",
        client.diagnostics[&uri]
    );

    let legacy_uri = "file:///legacy-no-trait.rc";
    let legacy = "edition \"2026\"\nx\nprocedure main\n  x += 1\n";
    client.open(legacy_uri, legacy);
    let legacy_comp = client.result("textDocument/completion", at(legacy_uri, legacy, 15));
    assert!(
        !legacy_comp
            .array()
            .unwrap()
            .iter()
            .any(|x| field(x, "label").str() == Some("trait")),
        "edition 2026 completion must not offer `trait`"
    );

    let nested_uri = "file:///nested-turbofish-sig.rc";
    let nested_src = "edition \"2027\"\nstruct Pair<T> { a: T, b: T }\nfn inspect<T>(p: &mut T) { skip }\np: Pair<Pair<u32>>\nfn main() {\n  cant inspect::<Pair<u32>>(&mut p)\n}\n";
    client.open(nested_uri, nested_src);
    let call_off = nested_src.find("(&mut p)").unwrap() + 1;
    let sig_help = client
        .result(
            "textDocument/signatureHelp",
            at(nested_uri, nested_src, call_off),
        )
        .encode();
    assert!(sig_help.contains("fn inspect<T>"), "{sig_help}");

    let impl_kw = src.find("impl Step for AddStep").unwrap() + 1;
    let impl_hover = client
        .result("textDocument/hover", at(&uri, &src, impl_kw))
        .encode();
    assert!(impl_hover.contains("trait"), "{impl_hover}");

    let self_kw = src.find("self.value +=").unwrap() + 1;
    let self_hover = client
        .result("textDocument/hover", at(&uri, &src, self_kw))
        .encode();
    assert!(self_hover.contains("AddStep"), "{self_hover}");
    client.close();
}
