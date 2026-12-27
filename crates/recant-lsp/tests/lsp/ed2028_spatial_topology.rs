#![doc = "End-to-end stdio LSP tests for recant/spatialTopology, partial-edit recovery, and semantic token delta."]

use crate::json::{Json, object, string};
use crate::protocol::{Client, at, doc, field, invalid, put};
use crate::queries::{range_between, started};
use std::fs;
use std::path::Path;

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

fn error_code(response: &Json) -> Option<i32> {
    field(field(response, "error"), "code").integer()
}

#[test]
fn spatial_topology_rpc_covers_valid_invalid_const_non2028_and_errors() {
    let mut client = started();
    let mut cap_client = Client::start();
    let init = cap_client.initialize();
    let exp = field(
        field(field(&init, "capabilities"), "experimental"),
        "recant",
    );
    assert_eq!(field(exp, "spatialTopology"), &Json::Bool(true));
    cap_client.close();

    for (file, exp_regions, exp_channels) in [
        ("pipeline_2stage.rc", 2usize, 1usize),
        ("fft_islands.rc", 2, 1),
        ("hetero_links.rc", 3, 4),
        ("commit_horizon.rc", 2, 1),
    ] {
        let (uri, text) = ed2028_source(file);
        client.open(&uri, &text);
        assert!(client.published(&uri, Some(1)).is_empty(), "{file}");
        let topo = client.result("recant/spatialTopology", doc(&uri));
        let topo_uri = client.result("recant/spatialTopology", object([("uri", string(&uri))]));
        assert_eq!(topo, topo_uri, "{file}");
        assert_eq!(
            field(&topo, "schema").str(),
            Some("recant.lsp.spatial_topology.v1")
        );
        assert_eq!(field(&topo, "uri").str(), Some(uri.as_str()));
        assert_eq!(field(&topo, "edition").str(), Some("2028"));
        assert_eq!(field(&topo, "spatial"), &Json::Bool(true));
        assert_eq!(field(&topo, "regions").array().unwrap().len(), exp_regions);
        assert_eq!(
            field(&topo, "channels").array().unwrap().len(),
            exp_channels
        );
        assert_eq!(
            field(&topo, "endpoints").array().unwrap().len(),
            exp_channels
        );
        let l13 = field(&topo, "law_l13");
        assert_eq!(field(l13, "valid"), &Json::Bool(true));
        assert_eq!(field(l13, "diagnostic_count").integer::<usize>(), Some(0));
        assert_eq!(
            field(l13, "l13_diagnostic_count").integer::<usize>(),
            Some(0)
        );
        assert!(field(l13, "codes").array().unwrap().is_empty());
    }

    let (commit_uri, _) = ed2028_source("commit_horizon.rc");
    let commit_topo = client.result("recant/spatialTopology", doc(&commit_uri));
    let ep = &field(&commit_topo, "endpoints").array().unwrap()[0];
    assert_eq!(field(ep, "channel").str(), Some("output"));
    assert_eq!(field(ep, "from").str(), Some("Source"));
    assert_eq!(field(ep, "to").str(), Some("Port"));
    assert_eq!(field(ep, "link").str(), Some("wire"));
    assert_eq!(field(ep, "elem_type").str(), Some("u32"));
    assert_eq!(field(ep, "capacity").integer::<u32>(), Some(2));
    let sites = field(ep, "sites").array().unwrap();
    assert_eq!(sites.len(), 2);
    assert_eq!(field(&sites[0], "operation").str(), Some("send"));
    assert_eq!(field(&sites[0], "region").str(), Some("Source"));
    assert_eq!(field(&sites[0], "procedure").str(), Some("emit"));
    assert_eq!(field(&sites[0], "place").str(), Some("value"));
    assert_eq!(field(&sites[1], "operation").str(), Some("commit"));
    assert_eq!(field(&sites[1], "region").str(), Some("Port"));
    assert_eq!(field(&sites[1], "procedure").str(), Some("flush"));
    assert_eq!(field(&sites[1], "place"), &Json::Null);

    let const_uri = "file:///spatial-rpc/const_cap.rc";
    let const_src = concat!(
        "edition \"2028\"\n",
        "const DEPTH = 2\n",
        "region A { x: u32; fn put() { send q, x } }\n",
        "region B { y: u32; fn take() { recv q, y } }\n",
        "channel q: Stream<u32, DEPTH + 1> from A to B via wdm\n",
        "fn main() { cant A::put(); cant B::take() }\n",
    );
    client.open(const_uri, const_src);
    assert!(client.published(const_uri, Some(1)).is_empty());
    let const_topo = client.result("recant/spatialTopology", doc(const_uri));
    let ch0 = &field(&const_topo, "channels").array().unwrap()[0];
    assert_eq!(field(ch0, "capacity").integer::<u32>(), Some(3));
    assert_eq!(field(ch0, "capacity_expr").str(), Some("DEPTH + 1"));

    let bad_l13_uri = "file:///spatial-rpc/bad_l13.rc";
    let bad_l13_src = concat!(
        "edition \"2028\"\n",
        "region Source { v: u32; fn emit() { send out, v } }\n",
        "region Port { fn flush() { commit out } }\n",
        "channel out: Stream<u32, 2> from Source to Port\n",
        "fn main() needs(Horizon) { cant Source::emit(); cant Port::flush() }\n",
    );
    client.open(bad_l13_uri, bad_l13_src);
    let _ = client.published(bad_l13_uri, Some(1));
    let bad_topo = client.result("recant/spatialTopology", doc(bad_l13_uri));
    assert_eq!(field(&bad_topo, "regions").array().unwrap().len(), 2);
    assert_eq!(field(&bad_topo, "channels").array().unwrap().len(), 1);
    let bad_l13 = field(&bad_topo, "law_l13");
    assert_eq!(field(bad_l13, "valid"), &Json::Bool(false));
    assert_eq!(
        field(bad_l13, "l13_diagnostic_count").integer::<usize>(),
        Some(1)
    );
    assert_eq!(
        field(bad_l13, "l13_codes"),
        &Json::Array(vec![string("R-SPT-008")])
    );

    let non2028_uri = "file:///spatial-rpc/ed2027.rc";
    client.open(
        non2028_uri,
        "edition \"2027\"\nx: u32\nfn main() { x += 1 }\n",
    );
    assert!(client.published(non2028_uri, Some(1)).is_empty());
    let non_topo = client.result("recant/spatialTopology", doc(non2028_uri));
    assert_eq!(field(&non_topo, "edition").str(), Some("2027"));
    assert_eq!(field(&non_topo, "spatial"), &Json::Bool(false));
    assert!(field(&non_topo, "regions").array().unwrap().is_empty());
    assert!(field(&non_topo, "channels").array().unwrap().is_empty());
    assert_eq!(
        field(field(&non_topo, "law_l13"), "valid"),
        &Json::Bool(true)
    );

    let syntax_uri = "file:///spatial-rpc/syntax_broken.rc";
    client.open(
        syntax_uri,
        "edition \"2028\"\nregion Broken at optical { x: u32\n fn step() { send \n",
    );
    let _ = client.published(syntax_uri, Some(1));
    let broken_topo = client.result("recant/spatialTopology", doc(syntax_uri));
    assert_eq!(field(&broken_topo, "edition").str(), Some("2028"));
    assert_eq!(field(&broken_topo, "regions").array().unwrap().len(), 1);
    assert_eq!(
        field(field(&broken_topo, "law_l13"), "valid"),
        &Json::Bool(false)
    );

    let unknown_resp = client.request("recant/spatialTopology", doc("file:///does-not-exist.rc"));
    assert_eq!(error_code(&unknown_resp), Some(-32001));

    for bad_params in [
        Json::Null,
        object([]),
        object([("textDocument", Json::Null)]),
        object([("uri", string("not a uri"))]),
        object([
            ("textDocument", object([("uri", string(const_uri))])),
            ("uri", string(non2028_uri)),
        ]),
    ] {
        invalid(&client.request("recant/spatialTopology", bad_params));
    }

    client.close();
}

#[test]
fn unqualified_calls_semantic_delta_and_partial_recovery() {
    let mut client = started();
    let unqualified_uri = "file:///spatial-nav/unqualified_and_partial.rc";
    let unqualified_src = concat!(
        "edition \"2028\"\n",
        "region Alpha { x: u32; fn put() { send q, x } }\n",
        "region Beta { y: u32; fn take() { recv q, y } }\n",
        "channel q: Stream<u32, 1> from Alpha to Beta // 🧭 Café\n",
        "fn main() { cant put(); cant take() }\n",
    );
    client.open(unqualified_uri, unqualified_src);
    assert!(client.published(unqualified_uri, Some(1)).is_empty());
    let put_call = unqualified_src.find("cant put").unwrap() + 5;
    let put_decl = unqualified_src.find("fn put").unwrap() + 3;
    let put_def = client.result(
        "textDocument/definition",
        at(unqualified_uri, unqualified_src, put_call),
    );
    assert_eq!(
        field(&put_def, "range"),
        &range_between(unqualified_src, put_decl, put_decl + 3)
    );
    let sem = client.result("textDocument/semanticTokens/full", doc(unqualified_uri));
    let prev_id = field(&sem, "resultId").str().unwrap().to_owned();
    let edited = unqualified_src.replace("Beta", "Gamma");
    client.did_change(unqualified_uri, 2, &edited);
    assert!(client.published(unqualified_uri, Some(2)).is_empty());
    let mut delta_params = doc(unqualified_uri);
    put(&mut delta_params, "previousResultId", string(prev_id));
    let delta = client.result("textDocument/semanticTokens/full/delta", delta_params);
    assert!(delta.get("edits").is_some(), "{delta:?}");

    let partial_uri = "file:///spatial-nav/partial_edit.rc";
    let partial_src = concat!(
        "edition \"2028\"\n",
        "region OpenIsland at optical {\n",
        "    acc: u32\n",
        "    fn push() { send pipe, acc }\n",
        "channel pipe: Stream<u32, 4> from OpenIsland to ",
    );
    client.open(partial_uri, partial_src);
    let _ = client.published(partial_uri, Some(1));
    let partial_syms = client.result("textDocument/documentSymbol", doc(partial_uri));
    assert!(
        partial_syms
            .array()
            .unwrap()
            .iter()
            .any(|s| field(s, "name").str() == Some("OpenIsland")),
        "{partial_syms:?}"
    );
    let partial_from = partial_src.find("from OpenIsland").unwrap() + 5;
    let partial_def = client.result(
        "textDocument/definition",
        at(partial_uri, partial_src, partial_from),
    );
    let open_decl = partial_src.find("region OpenIsland").unwrap() + 7;
    assert_eq!(
        field(&partial_def, "range"),
        &range_between(partial_src, open_decl, open_decl + "OpenIsland".len())
    );
    client.close();
}

#[test]
fn unfinished_procedure_recovers_later_regions_and_channels() {
    let mut client = started();
    let uri = "file:///spatial-nav/unfinished.rc";
    let head = "edition \"2028\"\nregion Sensor { sample: u32; fn emit() { send ";
    let filter = "region Filter { value: u32; fn take() { recv raw, value } }\n";
    let channels = concat!(
        "channel raw: Stream<u32, 1> from Sensor to Filter\n",
        "channel back: Stream<u32, 1> from Filter to Sensor\n",
    );
    for tail in [format!("{filter}{channels}"), format!("{channels}{filter}")] {
        let text = format!("{head}\n{tail}");
        client.open(uri, &text);
        assert!(!client.published(uri, Some(1)).is_empty());
        let outline = client.result("textDocument/documentSymbol", doc(uri));
        let names: Vec<_> = outline
            .array()
            .unwrap()
            .iter()
            .map(|s| field(s, "name").str().unwrap())
            .collect();
        for name in ["Sensor", "Filter", "raw", "back"] {
            assert!(names.contains(&name), "{names:?}");
        }
        let topology = client.result("recant/spatialTopology", doc(uri));
        let regions = field(&topology, "regions").array().unwrap();
        assert_eq!(regions.len(), 2);
        assert_eq!(
            field(&regions[0], "procedures"),
            &Json::Array(vec![string("emit")])
        );
        assert_eq!(field(&regions[1], "name").str(), Some("Filter"));
        assert_eq!(field(&topology, "channels").array().unwrap().len(), 2);
        let raw = &field(&topology, "endpoints").array().unwrap()[0];
        let site = &field(raw, "sites").array().unwrap()[0];
        assert_eq!(field(site, "region").str(), Some("Filter"));
        assert_eq!(field(site, "procedure").str(), Some("take"));
        assert_eq!(
            crate::queries::completion_labels(&mut client, uri, &text, head.len()),
            ["raw"]
        );
    }
    client.close();
}

#[test]
fn recovered_procedure_types_do_not_expose_parameters_as_region_state() {
    let mut client = started();
    let uri = "file:///spatial-nav/typed_params.rc";
    for ty in ["struct Packet", "enum Tag"] {
        let text = format!(
            "edition \"2028\"\nregion Sensor {{ sample: u32; fn emit(s: {ty}, n: u32) {{ send raw, sample }}\n"
        );
        client.open(uri, &text);
        assert!(!client.published(uri, Some(1)).is_empty());
        let topology = client.result("recant/spatialTopology", doc(uri));
        let region = &field(&topology, "regions").array().unwrap()[0];
        let state = field(region, "state").array().unwrap();
        assert_eq!(state.len(), 1, "{ty}: {state:?}");
        assert_eq!(field(&state[0], "name").str(), Some("sample"));
    }
    client.close();
}
