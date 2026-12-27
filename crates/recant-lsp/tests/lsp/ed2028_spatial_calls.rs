use super::{decode_semantic_tokens, find_token, refs_at};
use crate::json::Json;
use crate::protocol::{apply, at, doc, field, rename};
use crate::queries::{assert_clean, hover_markdown, range_between, started};

const URI: &str = "file:///spatial-nav/calls.rc";

#[test]
fn enclosing_region_shadows_global_only_inside_its_own_procedures() {
    let text = concat!(
        "edition \"2028\"\n",
        "fn helper() {}\n",
        "region Producer {\n",
        "    x: u32\n",
        "    fn helper() { x += 1 }\n",
        "    fn emit() { cant helper(); send q, x }\n",
        "}\n",
        "region Consumer { y: u32; fn take() { recv q, y } }\n",
        "channel q: Stream<u32, 2> from Producer to Consumer\n",
        "fn main() { cant helper(); cant Producer::emit(); cant Consumer::take() }\n",
    );
    let mut client = started();
    assert_clean(&mut client, URI, text);
    let global = text.find("fn helper").unwrap() + 3;
    let local = text.rfind("fn helper").unwrap() + 3;
    let inside = text.find("cant helper").unwrap() + 5;
    let outside = text.rfind("cant helper").unwrap() + 5;
    let tokens =
        decode_semantic_tokens(&client.result("textDocument/semanticTokens/full", doc(URI)));
    for (decl, call, kind) in [(local, inside, 6), (global, outside, 5)] {
        let def = client.result("textDocument/definition", at(URI, text, call));
        assert_eq!(field(&def, "range"), &range_between(text, decl, decl + 6));
        assert_eq!(find_token(&tokens, text, call, 6), (kind, 0));
        let note = hover_markdown(&mut client, URI, text, call).unwrap();
        assert_eq!(
            note.contains("Region procedure in `Producer`"),
            decl == local,
            "{note}"
        );
        let refs = refs_at(&mut client, URI, text, decl, false);
        assert_eq!(refs.len(), 1);
        assert_eq!(
            field(&refs[0], "range"),
            &range_between(text, call, call + 6)
        );
        let highlights = client.result("textDocument/documentHighlight", at(URI, text, call));
        let ranges: Vec<_> = highlights
            .array()
            .unwrap()
            .iter()
            .map(|item| field(item, "range"))
            .collect();
        assert_eq!(
            ranges,
            [
                &range_between(text, decl, decl + 6),
                &range_between(text, call, call + 6)
            ]
        );
        let edit = client.result("textDocument/rename", rename(URI, text, decl, "renamed"));
        let mut expected = text.to_owned();
        expected.replace_range(call..call + 6, "renamed");
        expected.replace_range(decl..decl + 6, "renamed");
        let renamed = apply(text, field(field(&edit, "changes"), URI));
        assert_eq!(renamed, expected);
    }
    client.close();
}

#[test]
fn unqualified_turbofish_resolves_to_unique_region_procedure() {
    let text = concat!(
        "edition \"2028\"\n",
        "region Producer { x: u32; fn emit<const N: u32>() { x += N; send q, x } }\n",
        "region Consumer { y: u32; fn take() { recv q, y } }\n",
        "channel q: Stream<u32, 2> from Producer to Consumer\n",
        "fn main() { cant emit::<2>(); cant Consumer::take() }\n",
    );
    let mut client = started();
    assert_clean(&mut client, URI, text);
    let decl = text.find("fn emit").unwrap() + 3;
    let call = text.find("emit::<").unwrap();
    let def = client.result("textDocument/definition", at(URI, text, call));
    assert_eq!(field(&def, "range"), &range_between(text, decl, decl + 4));
    let refs = refs_at(&mut client, URI, text, decl, false);
    assert_eq!(refs.len(), 1);
    assert_eq!(
        field(&refs[0], "range"),
        &range_between(text, call, call + 4)
    );
    let edit = client.result("textDocument/rename", rename(URI, text, call, "push"));
    let renamed = apply(text, field(field(&edit, "changes"), URI));
    assert_eq!(renamed, text.replace("emit", "push"));
    assert_clean(&mut client, URI, &renamed);
    client.close();
}

#[test]
fn endpoint_keywords_describe_the_producer_and_consumer() {
    let text = concat!(
        "edition \"2028\"\n",
        "region Alpha {}\n",
        "region Beta {}\n",
        "channel q: Stream<u32, 2> from Alpha to Beta via wdm\n",
        "fn main() { from 1 == 1 {} loop {} until 1 == 1 }\n",
    );
    let mut client = started();
    assert_clean(&mut client, URI, text);
    for (keyword, role, region) in [("from", "producer", "Alpha"), ("to", "consumer", "Beta")] {
        let offset = text.find(keyword).unwrap();
        let hover = client.result("textDocument/hover", at(URI, text, offset));
        assert_ne!(hover, Json::Null);
        assert_eq!(
            field(&hover, "range"),
            &range_between(text, offset, offset + keyword.len())
        );
        let contents = field(&hover, "contents");
        assert_eq!(field(contents, "kind").str(), Some("markdown"));
        let note = field(contents, "value").str().unwrap();
        for expected in [
            format!("**{keyword}**"),
            role.to_owned(),
            format!("`{region}`"),
            "`q`".to_owned(),
        ] {
            assert!(note.contains(&expected), "{note}");
        }
    }
    let loop_note = hover_markdown(&mut client, URI, text, text.rfind("from").unwrap()).unwrap();
    assert!(loop_note.contains("reversible loop"), "{loop_note}");
    client.close();
}

#[test]
fn region_hover_shows_one_secret_qualifier_per_item() {
    let text = "edition \"2028\"\nregion Alpha { secret s1: u32; s2: secret u32 }\nfn main() {}\n";
    let mut client = started();
    assert_clean(&mut client, URI, text);
    let note = hover_markdown(&mut client, URI, text, text.find("Alpha").unwrap()).unwrap();
    assert!(
        note.contains("`secret s1: u32`") && note.contains("`s2: secret u32`"),
        "{note}"
    );
    client.close();
}
