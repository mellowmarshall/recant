use crate::json::{Json, number, object, string};
use crate::protocol::{Client, at, byte, doc, field, put};
use crate::queries::{assert_clean, range_between, ranged_doc, started};

mod qualified;
mod recovery;
mod renames;

const URI: &str = "file:///spatial/pipeline.rc";
const PIPELINE: &str = r#"edition "2028"
const DEPTH = 2
region Emitter { a: u32; fn emit() { send ingress, a } }
region Mixer at rtwo {
    value: u32
    fn step() { recv ingress, value; send mixed, value }
}
region Relay at optical { x: u32; fn relay() { recv mixed, x; send bus, x } }
region Reader at native { y: u32; fn read() { recv bus, y; send outbox, y } }
region Port at pisa { fn flush() needs(Horizon) { commit outbox } }
channel ingress: Stream<u32, DEPTH + 1> from Emitter to Mixer
channel mixed: Stream<u32, DEPTH> from Mixer to Relay via hybrid_bond
channel bus: Stream<u32, 4> from Relay to Reader via serdes
channel outbox: Stream<u32, 1> from Reader to Port via wdm
fn main() needs(Horizon) {
    cant Emitter::emit()
    recant Emitter::emit()
    cant Emitter::emit()
    cant Mixer::step()
    cant Relay::relay()
    cant Reader::read()
    cant Port::flush()
}
"#;

fn hints(client: &mut Client, text: &str, start: usize, end: usize) -> Vec<(usize, String)> {
    client
        .result("textDocument/inlayHint", ranged_doc(URI, text, start, end))
        .array()
        .unwrap()
        .iter()
        .map(|hint| {
            (
                byte(text, field(hint, "position")),
                field(hint, "label").str().unwrap().to_owned(),
            )
        })
        .collect()
}

fn lenses(client: &mut Client, text: &str) -> Vec<Json> {
    let result = client.result("textDocument/codeLens", doc(URI));
    let items = result.array().unwrap();
    assert!(
        items
            .iter()
            .map(|lens| byte(text, field(field(lens, "range"), "start")))
            .is_sorted()
    );
    items
        .iter()
        .filter(|item| {
            matches!(
                item.get("data")
                    .and_then(|d| d.get("kind"))
                    .and_then(Json::str),
                Some("region" | "channel")
            )
        })
        .cloned()
        .collect()
}

fn title(lens: &Json) -> &str {
    field(field(lens, "command"), "title").str().unwrap()
}

fn references(client: &mut Client, text: &str, offset: usize, declaration: bool) -> Vec<Json> {
    let mut params = at(URI, text, offset);
    put(
        &mut params,
        "context",
        object([("includeDeclaration", Json::Bool(declaration))]),
    );
    client
        .result("textDocument/references", params)
        .array()
        .unwrap()
        .iter()
        .map(|item| {
            assert_eq!(field(item, "uri").str(), Some(URI));
            field(item, "range").clone()
        })
        .collect()
}

fn check_sites(client: &mut Client, text: &str, name: &str, declaration: &str, sites: &[usize]) {
    let decl = text.find(declaration).unwrap() + declaration.len() - name.len();
    let range = |start| range_between(text, start, start + name.len());
    let expected: Vec<_> = sites
        .iter()
        .map(|&i| {
            object([
                ("range", range(i)),
                ("kind", number(if i == decl { 3 } else { 2 })),
            ])
        })
        .collect();
    for &site in sites {
        let offset = site + name.len() / 2;
        let params = at(URI, text, offset);
        let def = client.result("textDocument/definition", params.clone());
        assert_eq!(def, object([("uri", string(URI)), ("range", range(decl))]));
        let prepare = client.result("textDocument/prepareRename", params.clone());
        assert_eq!(
            prepare,
            object([("range", range(site)), ("placeholder", string(name))])
        );
        let highlights = client.result("textDocument/documentHighlight", params);
        assert_eq!(highlights.array().unwrap(), expected);
        for include in [false, true] {
            let ranges: Vec<_> = sites
                .iter()
                .copied()
                .filter(|&i| include || i != decl)
                .map(range)
                .collect();
            assert_eq!(references(client, text, offset, include), ranges);
        }
    }
}

fn occurrences(text: &str, name: &str) -> Vec<usize> {
    text.match_indices(name).map(|(i, _)| i).collect()
}

#[test]
fn hints_are_ordered_and_filtered_at_the_insertion_position() {
    let mut client = started();
    let text = PIPELINE;
    assert_clean(&mut client, URI, text);
    let expected = [
        ("region Emitter", "@pisa"),
        ("send ingress", "Emitter -> Mixer · Stream<u32, 3> · wire"),
        ("recv ingress", "Emitter -> Mixer · Stream<u32, 3> · wire"),
        (
            "send mixed",
            "Mixer -> Relay · Stream<u32, 2> · hybrid_bond",
        ),
        (
            "recv mixed",
            "Mixer -> Relay · Stream<u32, 2> · hybrid_bond",
        ),
        ("send bus", "Relay -> Reader · Stream<u32, 4> · serdes"),
        ("recv bus", "Relay -> Reader · Stream<u32, 4> · serdes"),
        ("send outbox", "Reader -> Port · Stream<u32, 1> · wdm"),
        (
            "commit outbox",
            "Reader -> Port · Stream<u32, 1> · wdm · horizon",
        ),
    ]
    .map(|(needle, label)| (text.find(needle).unwrap() + needle.len(), label.to_owned()));
    assert_eq!(hints(&mut client, text, 0, text.len()), expected);
    for (offset, label) in expected {
        assert_eq!(hints(&mut client, text, offset, offset), [(offset, label)]);
        assert!(hints(&mut client, text, offset - 1, offset - 1).is_empty());
    }
    client.close();
}

#[test]
fn lenses_describe_each_region_and_channel_in_selection_order() {
    let mut client = started();
    let text = PIPELINE;
    assert_clean(&mut client, URI, text);
    let items = lenses(&mut client, text);
    assert_eq!(items, lenses(&mut client, text));
    assert_eq!(items.len(), 9);
    let check_selection = |item, name: &str, kind: &str| {
        let start = text.find(&format!("{kind} {name}")).unwrap() + kind.len() + 1;
        assert_eq!(
            field(item, "range"),
            &range_between(text, start, start + name.len())
        );
    };
    for (item, (name, arch, state, channels)) in items.iter().zip([
        ("Emitter", "pisa", 1, 1),
        ("Mixer", "rtwo", 1, 2),
        ("Relay", "optical", 1, 2),
        ("Reader", "native", 1, 2),
        ("Port", "pisa", 0, 1),
    ]) {
        check_selection(item, name, "region");
        assert_eq!(
            title(item),
            format!("@{arch} · {state} state · 1 procs · {channels} channels")
        );
        assert_eq!(
            field(item, "data"),
            &object([
                ("kind", string("region")),
                ("region", string(name)),
                ("arch", string(arch)),
                ("stateCount", number(state)),
                ("procCount", number(1)),
                ("channelCount", number(channels))
            ])
        );
    }
    for (item, (name, from, to, link, cap, recvs, commits)) in items[5..].iter().zip([
        ("ingress", "Emitter", "Mixer", "wire", 3, 1, 0),
        ("mixed", "Mixer", "Relay", "hybrid_bond", 2, 1, 0),
        ("bus", "Relay", "Reader", "serdes", 4, 1, 0),
        ("outbox", "Reader", "Port", "wdm", 1, 0, 1),
    ]) {
        check_selection(item, name, "channel");
        let status = if commits == 0 {
            "reversible"
        } else {
            "commit horizon"
        };
        assert_eq!(
            title(item),
            format!(
                "{from} -> {to} · Stream<u32, {cap}> · {link} · 1 send / {recvs} recv · {status}"
            )
        );
        assert_eq!(
            field(item, "data"),
            &object([
                ("kind", string("channel")),
                ("channel", string(name)),
                ("from", string(from)),
                ("to", string(to)),
                ("link", string(link)),
                ("capacity", number(cap)),
                ("sends", number(1)),
                ("recvs", number(recvs)),
                ("commits", number(commits)),
                ("reversible", Json::Bool(commits == 0)),
            ])
        );
    }
    client.close();
}

#[test]
fn every_operation_endpoint_qualifier_and_declaration_is_navigable() {
    let mut client = started();
    assert_clean(&mut client, URI, PIPELINE);
    for (kind, name) in [
        ("region", "Emitter"),
        ("region", "Mixer"),
        ("region", "Port"),
        ("channel", "ingress"),
        ("channel", "outbox"),
    ] {
        check_sites(
            &mut client,
            PIPELINE,
            name,
            &format!("{kind} {name}"),
            &occurrences(PIPELINE, name),
        );
    }
    client.close();
}
