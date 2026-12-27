#![doc = "End-to-end stdio LSP tests for Edition 2028 outline, semantic tokens, hover, definition, and references."]

use crate::json::{Json, number, object, string};
use crate::protocol::{Client, at, doc, field, put};
use crate::queries::{hover_markdown, range_between, ranged_doc, started};
use std::fs;
use std::path::Path;

const SPEC_FILES: &[&str] = &[
    "pipeline_2stage.rc",
    "fft_islands.rc",
    "hetero_links.rc",
    "commit_horizon.rc",
];

#[path = "ed2028_spatial_calls.rs"]
mod calls;

fn ed2028_source(name: &str) -> (String, String) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../spec/lang/ed2028")
        .join(name)
        .canonicalize()
        .unwrap();
    let text = fs::read_to_string(&path).unwrap();
    let uri = crate::protocol::file_uri(&path);
    (uri, text)
}

fn decode_semantic_tokens(raw: &Json) -> Vec<(usize, usize, usize, usize, usize)> {
    let values: Vec<usize> = field(raw, "data")
        .array()
        .unwrap()
        .iter()
        .map(|v| v.integer::<usize>().unwrap())
        .collect();
    assert_eq!(values.len() % 5, 0, "{values:?}");
    let mut out = Vec::with_capacity(values.len() / 5);
    let (mut line, mut col) = (0usize, 0usize);
    for chunk in values.as_chunks::<5>().0 {
        let dl = chunk[0];
        let dc = chunk[1];
        let len = chunk[2];
        let kind = chunk[3];
        let mods = chunk[4];
        assert!(len > 0, "zero-length semantic token: {chunk:?}");
        assert!(kind < 13, "invalid token type {kind}");
        assert!(mods < 8, "invalid token modifiers {mods}");
        line += dl;
        col = if dl == 0 { col + dc } else { dc };
        if let Some(&(pl, pc, plen, _, _)) = out.last() {
            assert!(
                (line, col) >= (pl, pc + plen) || line > pl,
                "overlapping or unsorted token: prev=({pl},{pc},len={plen}) cur=({line},{col},len={len})"
            );
        }
        out.push((line, col, len, kind, mods));
    }
    out
}

fn token_pos(text: &str, offset: usize) -> (usize, usize) {
    let prefix = &text[..offset];
    let line = prefix.bytes().filter(|&b| b == b'\n').count();
    let col = prefix.rsplit('\n').next().unwrap().encode_utf16().count();
    (line, col)
}

fn find_token(
    tokens: &[(usize, usize, usize, usize, usize)],
    text: &str,
    offset: usize,
    len: usize,
) -> (usize, usize) {
    let (line, col) = token_pos(text, offset);
    let hit = tokens
        .iter()
        .find(|&&(l, c, n, _, _)| l == line && c == col && n == len)
        .unwrap_or_else(|| panic!("missing token at ({line},{col}) len={len}: {tokens:?}"));
    (hit.3, hit.4)
}

fn refs_at(
    client: &mut Client,
    uri: &str,
    text: &str,
    offset: usize,
    include_decl: bool,
) -> Vec<Json> {
    let mut params = at(uri, text, offset);
    put(
        &mut params,
        "context",
        object([("includeDeclaration", Json::Bool(include_decl))]),
    );
    client
        .result("textDocument/references", params)
        .array()
        .unwrap()
        .to_vec()
}

#[test]
fn outline_covers_regions_state_procedures_and_channels_across_all_spec_files() {
    let mut client = started();
    for file in SPEC_FILES {
        let (uri, text) = ed2028_source(file);
        client.open(&uri, &text);
        assert!(client.published(&uri, Some(1)).is_empty(), "{file}");
        let symbols = client.result("textDocument/documentSymbol", doc(&uri));
        let items = symbols.array().unwrap();
        assert!(!items.is_empty(), "{file}");
        for item in items {
            let range = field(item, "range");
            let sel = field(item, "selectionRange");
            let s0 = crate::protocol::byte(&text, field(range, "start"));
            let e0 = crate::protocol::byte(&text, field(range, "end"));
            let s1 = crate::protocol::byte(&text, field(sel, "start"));
            let e1 = crate::protocol::byte(&text, field(sel, "end"));
            assert!(s0 <= s1 && e1 <= e0, "{file}: {item:?}");
        }
    }

    let (uri, text) = ed2028_source("hetero_links.rc");
    let symbols = client.result("textDocument/documentSymbol", doc(&uri));
    let items = symbols.array().unwrap();
    let find_sym = |name: &str| {
        items
            .iter()
            .find(|s| field(s, "name").str() == Some(name))
            .unwrap_or_else(|| panic!("missing symbol {name}: {items:?}"))
    };
    let sensor = find_sym("Sensor");
    assert_eq!(field(sensor, "kind"), &number(3));
    assert_eq!(field(sensor, "detail").str(), Some("at native"));
    let sensor_at = text.find("region Sensor").unwrap() + 7;
    assert_eq!(
        field(sensor, "selectionRange"),
        &range_between(&text, sensor_at, sensor_at + 6)
    );
    let sensor_kids: Vec<(&str, u8)> = field(sensor, "children")
        .array()
        .unwrap()
        .iter()
        .map(|k| {
            (
                field(k, "name").str().unwrap(),
                field(k, "kind").integer::<u8>().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        sensor_kids,
        [("sample", 13), ("reply", 13), ("emit", 12), ("finish", 12)]
    );
    assert_eq!(field(find_sym("Sink"), "detail").str(), Some("at pisa"));

    for (name, expected_detail) in [
        ("raw", "Stream<u32, 1> from Sensor to Filter via wire"),
        (
            "filtered",
            "Stream<u32, 2> from Filter to Sink via hybrid_bond",
        ),
        ("feedback", "Stream<u32, 3> from Sink to Sensor via serdes"),
        ("copy", "Stream<u32, 4> from Sink to Filter via wdm"),
    ] {
        let ch = find_sym(name);
        assert_eq!(field(ch, "kind"), &number(24));
        assert_eq!(field(ch, "detail").str(), Some(expected_detail));
    }

    let (commit_uri, _) = ed2028_source("commit_horizon.rc");
    let commit_syms = client.result("textDocument/documentSymbol", doc(&commit_uri));
    let output_ch = commit_syms
        .array()
        .unwrap()
        .iter()
        .find(|s| field(s, "name").str() == Some("output"))
        .unwrap();
    assert_eq!(field(output_ch, "kind"), &number(24));
    assert_eq!(
        field(output_ch, "detail").str(),
        Some("Stream<u32, 2> from Source to Port via wire")
    );

    let ws = client.result("workspace/symbol", object([("query", string("Filter"))]));
    assert!(
        ws.array()
            .unwrap()
            .iter()
            .any(|s| field(s, "name").str() == Some("Filter") && field(s, "kind") == &number(3))
    );
    client.close();
}

#[test]
fn semantic_tokens_are_monotonic_non_overlapping_and_edition_safe() {
    let mut client = started();
    for file in SPEC_FILES {
        let (uri, text) = ed2028_source(file);
        client.open(&uri, &text);
        assert!(client.published(&uri, Some(1)).is_empty(), "{file}");
        let full = client.result("textDocument/semanticTokens/full", doc(&uri));
        let decoded = decode_semantic_tokens(&full);
        assert!(!decoded.is_empty(), "{file}");
        let ranged = client.result(
            "textDocument/semanticTokens/range",
            ranged_doc(&uri, &text, 0, text.len()),
        );
        assert_eq!(decode_semantic_tokens(&ranged), decoded, "{file}");
    }

    let (uri, text) = ed2028_source("pipeline_2stage.rc");
    let full = client.result("textDocument/semanticTokens/full", doc(&uri));
    let decoded = decode_semantic_tokens(&full);
    for (needle, skip, len, expected) in [
        ("region Producer", 0, 6, (0, 0)),
        ("region Producer", 7, 8, (1, 1)),
        ("at 2lal", 0, 2, (0, 0)),
        ("2lal", 0, 4, (4, 2)),
        ("optical", 0, 7, (4, 2)),
        ("channel samples", 0, 7, (0, 0)),
        ("channel samples", 8, 7, (7, 3)),
        ("Stream<", 0, 6, (1, 0)),
        ("from Producer", 5, 8, (1, 0)),
        ("via wdm", 4, 3, (4, 2)),
        ("send samples", 0, 4, (0, 0)),
        ("send samples", 5, 7, (7, 2)),
    ] {
        let at = text.find(needle).unwrap() + skip;
        assert_eq!(find_token(&decoded, &text, at, len), expected, "{needle}");
    }

    let legacy_uri = "file:///spatial-compat/ed2027_vars.rc";
    let legacy_src = concat!(
        "edition \"2027\"\n",
        "region: u32\nchannel: u32\nsend: u32\nrecv: u32\ncommit: u32\nvia: u32\nat: u32\n",
        "fn main() { region += 1; channel += 1; send += 1; recv += 1; commit += 1; via += 1; at += 1 }\n",
    );
    client.open(legacy_uri, legacy_src);
    assert!(client.published(legacy_uri, Some(1)).is_empty());
    let legacy_full = client.result("textDocument/semanticTokens/full", doc(legacy_uri));
    let legacy_decoded = decode_semantic_tokens(&legacy_full);
    for word in ["region", "channel", "send", "recv", "commit", "via", "at"] {
        let decl_at = legacy_src.find(&format!("{word}: u32")).unwrap();
        assert_eq!(
            find_token(&legacy_decoded, legacy_src, decl_at, word.len()),
            (7, 1),
            "{word}"
        );
    }
    client.close();
}

#[test]
fn edition_2026_spatial_names_are_plain_variables() {
    let mut client = started();
    let uri = "file:///spatial-compat/ed2026_vars.rc";
    let text = concat!(
        "edition \"2026\"\n",
        "u32 region\nu32 channel\nu32 send\nu32 recv\nu32 commit\nu32 via\nu32 at\nu32 Stream\n",
        "procedure main\n",
        "  region += 1; channel += 1; send += 1; recv += 1;\n",
        "  commit += 1; via += 1; at += 1; Stream += 1\n",
    );
    crate::queries::assert_clean(&mut client, uri, text);
    let tokens =
        decode_semantic_tokens(&client.result("textDocument/semanticTokens/full", doc(uri)));
    for name in [
        "region", "channel", "send", "recv", "commit", "via", "at", "Stream",
    ] {
        let decl = text.find(&format!("u32 {name}\n")).unwrap() + 4;
        let usage = text.find(&format!("{name} +=")).unwrap();
        assert_eq!(
            find_token(&tokens, text, decl, name.len()),
            (7, 1),
            "{name}"
        );
        assert_eq!(
            find_token(&tokens, text, usage, name.len()),
            (7, 0),
            "{name}"
        );
        let hover = hover_markdown(&mut client, uri, text, usage).unwrap();
        assert!(
            hover.contains("**variable") && hover.contains(name),
            "{hover}"
        );
        let def = client.result("textDocument/definition", at(uri, text, usage));
        assert_eq!(
            field(&def, "range"),
            &range_between(text, decl, decl + name.len())
        );
    }
    let topology = client.result("recant/spatialTopology", doc(uri));
    assert_eq!(field(&topology, "spatial"), &Json::Bool(false));
    client.close();
}

#[test]
fn hover_covers_regions_channels_operations_fabrics_and_state() {
    let mut client = started();
    let (hetero_uri, hetero_src) = ed2028_source("hetero_links.rc");
    client.open(&hetero_uri, &hetero_src);
    assert!(client.published(&hetero_uri, Some(1)).is_empty());

    let sensor_at = hetero_src.find("from Sensor").unwrap() + 5;
    let sensor_hover = hover_markdown(&mut client, &hetero_uri, &hetero_src, sensor_at).unwrap();
    for needle in [
        "**region · `native`**",
        "`sample: u32`",
        "`reply: u32`",
        "Outbound channels: `raw`",
        "Inbound channels: `feedback`",
    ] {
        assert!(sensor_hover.contains(needle), "{needle}:\n{sensor_hover}");
    }

    let sink_at = hetero_src.find("region Sink").unwrap() + 7;
    let sink_hover = hover_markdown(&mut client, &hetero_uri, &hetero_src, sink_at).unwrap();
    assert!(sink_hover.contains("`pisa` (default)"), "{sink_hover}");

    let filtered_at = hetero_src.find("send filtered, value").unwrap() + 5;
    let filtered_hover =
        hover_markdown(&mut client, &hetero_uri, &hetero_src, filtered_at).unwrap();
    for needle in [
        "**channel · `Stream<u32, 2>`**",
        "Route: `Filter` -> `Sink`",
        "Capacity: `2` elements",
        "`hybrid_bond`",
    ] {
        assert!(
            filtered_hover.contains(needle),
            "{needle}:\n{filtered_hover}"
        );
    }

    let send_at = hetero_src.find("send raw, sample").unwrap();
    let send_hover = hover_markdown(&mut client, &hetero_uri, &hetero_src, send_at).unwrap();
    for needle in [
        "**send**",
        "Stream<u32, 1> from Sensor to Filter via wire",
        "Producer endpoint (`from Sensor`)",
        "Law L13 linearity",
    ] {
        assert!(send_hover.contains(needle), "{needle}:\n{send_hover}");
    }

    let recv_at = hetero_src.find("recv raw, value").unwrap();
    let recv_hover = hover_markdown(&mut client, &hetero_uri, &hetero_src, recv_at).unwrap();
    for needle in [
        "**recv**",
        "Consumer endpoint (`to Filter`)",
        "Law L13 linearity",
    ] {
        assert!(recv_hover.contains(needle), "{needle}:\n{recv_hover}");
    }

    let sample_at = hetero_src.find("send raw, sample").unwrap() + "send raw, ".len();
    let sample_hover = hover_markdown(&mut client, &hetero_uri, &hetero_src, sample_at).unwrap();
    assert!(
        sample_hover.contains("u32") && sample_hover.contains("Region state owned by `Sensor`"),
        "{sample_hover}"
    );

    let arch_at = hetero_src.find("at rtwo").unwrap() + 3;
    let arch_hover = hover_markdown(&mut client, &hetero_uri, &hetero_src, arch_at).unwrap();
    assert!(
        arch_hover.contains("**rtwo** · region architecture"),
        "{arch_hover}"
    );

    let link_at = hetero_src.find("via serdes").unwrap() + 4;
    let link_hover = hover_markdown(&mut client, &hetero_uri, &hetero_src, link_at).unwrap();
    assert!(
        link_hover.contains("**serdes** · channel link fabric"),
        "{link_hover}"
    );

    let (commit_uri, commit_src) = ed2028_source("commit_horizon.rc");
    client.open(&commit_uri, &commit_src);
    assert!(client.published(&commit_uri, Some(1)).is_empty());
    let commit_at = commit_src.find("commit output").unwrap();
    let commit_hover = hover_markdown(&mut client, &commit_uri, &commit_src, commit_at).unwrap();
    for needle in [
        "**commit**",
        "Consumer horizon endpoint (`to Port`)",
        "Law L13 horizon",
        "needs(Horizon)",
    ] {
        assert!(commit_hover.contains(needle), "{needle}:\n{commit_hover}");
    }
    client.close();
}

#[test]
fn definition_references_and_utf16_unicode_offsets_are_exact() {
    let mut client = started();
    let uri = "file:///spatial-nav/unicode_pipeline.rc";
    let src = concat!(
        "edition \"2028\"\n",
        "/// 🧭 Café producer island\n",
        "region Producer at 2lal {\n",
        "    first: u32\n",
        "    fn emit() { send samples, first }\n",
        "}\n",
        "/// 🔬 Naïve consumer island\n",
        "region Consumer at optical {\n",
        "    first: u32\n",
        "    fn take() { recv samples, first }\n",
        "}\n",
        "channel samples: Stream<u32, 2> from Producer to Consumer via wdm\n",
        "fn main() {\n",
        "    cant Producer::emit()\n",
        "    cant Consumer::take()\n",
        "}\n",
    );
    client.open(uri, src);
    assert!(client.published(uri, Some(1)).is_empty());

    let prod_decl = src.find("region Producer").unwrap() + 7;
    let cons_decl = src.find("region Consumer").unwrap() + 7;
    let ch_decl = src.find("channel samples").unwrap() + 8;
    let prod_first_decl = src.find("    first: u32").unwrap() + 4;
    let cons_first_decl = src.rfind("    first: u32").unwrap() + 4;
    let emit_decl = src.find("fn emit").unwrap() + 3;

    let from_prod = src.find("from Producer").unwrap() + 5;
    let to_cons = src.find("to Consumer").unwrap() + 3;
    let send_ch = src.find("send samples").unwrap() + 5;
    let recv_ch = src.find("recv samples").unwrap() + 5;
    let send_first = src.find("send samples, first").unwrap() + "send samples, ".len();
    let recv_first = src.find("recv samples, first").unwrap() + "recv samples, ".len();
    let call_prod = src.find("cant Producer::emit").unwrap() + 5;
    let call_emit = src.find("Producer::emit").unwrap() + "Producer::".len();

    for (use_at, def_at, len) in [
        (from_prod, prod_decl, "Producer".len()),
        (to_cons, cons_decl, "Consumer".len()),
        (call_prod, prod_decl, "Producer".len()),
        (call_emit, emit_decl, "emit".len()),
        (send_ch, ch_decl, "samples".len()),
        (recv_ch, ch_decl, "samples".len()),
        (send_first, prod_first_decl, "first".len()),
        (recv_first, cons_first_decl, "first".len()),
    ] {
        let def = client.result("textDocument/definition", at(uri, src, use_at));
        assert_eq!(field(&def, "uri").str(), Some(uri));
        assert_eq!(
            field(&def, "range"),
            &range_between(src, def_at, def_at + len),
            "use_at={use_at}"
        );
    }

    let prod_refs_all = refs_at(&mut client, uri, src, from_prod, true);
    assert_eq!(prod_refs_all.len(), 3, "{prod_refs_all:?}");
    let prod_refs_no_decl = refs_at(&mut client, uri, src, prod_decl, false);
    assert_eq!(prod_refs_no_decl.len(), 2, "{prod_refs_no_decl:?}");

    let ch_refs_all = refs_at(&mut client, uri, src, send_ch, true);
    assert_eq!(ch_refs_all.len(), 3, "{ch_refs_all:?}");
    let ch_refs_no_decl = refs_at(&mut client, uri, src, ch_decl, false);
    assert_eq!(ch_refs_no_decl.len(), 2, "{ch_refs_no_decl:?}");

    let prod_first_refs = refs_at(&mut client, uri, src, prod_first_decl, true);
    assert_eq!(prod_first_refs.len(), 2, "{prod_first_refs:?}");
    let cons_first_refs = refs_at(&mut client, uri, src, cons_first_decl, true);
    assert_eq!(cons_first_refs.len(), 2, "{cons_first_refs:?}");
    assert_ne!(prod_first_refs, cons_first_refs);

    let prod_hover = hover_markdown(&mut client, uri, src, from_prod).unwrap();
    assert!(
        prod_hover.contains("🧭 Café producer island"),
        "{prod_hover}"
    );

    let hl = client.result("textDocument/documentHighlight", at(uri, src, send_first));
    let hl_items = hl.array().unwrap();
    assert_eq!(hl_items.len(), 2, "{hl_items:?}");
    assert!(
        hl_items
            .iter()
            .all(|h| field(h, "kind").integer::<u8>() == Some(3)),
        "{hl_items:?}"
    );
    client.close();
}
