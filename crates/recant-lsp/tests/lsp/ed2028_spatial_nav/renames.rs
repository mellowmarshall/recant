use super::{PIPELINE, URI, check_sites, hints, lenses, occurrences, references, title};
use crate::json::{Json, object};
use crate::protocol::{Client, apply, at, doc, field, invalid, rename};
use crate::queries::{assert_clean, range_between, started};

pub(super) fn renamed(client: &mut Client, text: &str, offset: usize, name: &str) -> String {
    let edit = client.result("textDocument/rename", rename(URI, text, offset, name));
    let changes = field(&edit, "changes");
    let edits = field(changes, URI);
    assert_eq!(changes, &object([(URI, edits.clone())]));
    apply(text, edits)
}

#[test]
fn apply_edits_and_refresh_navigation_lenses_hints_and_topology() {
    let mut client = started();
    let mut text = PIPELINE.to_owned();
    assert_clean(&mut client, URI, &text);
    for (version, needle, kind, old, new) in [
        (2, "Mixer::step", "region", "Mixer", "Integrator"),
        (3, "ingress,", "channel", "ingress", "messages"),
        (4, "outbox }", "channel", "outbox", "result_bus"),
    ] {
        let output = renamed(&mut client, &text, text.find(needle).unwrap(), new);
        assert_eq!(output, text.replace(old, new));
        text = output;
        client.did_change(URI, version, &text);
        let diagnostics = client.published(URI, Some(version));
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
        check_sites(
            &mut client,
            &text,
            new,
            &format!("{kind} {new}"),
            &occurrences(&text, new),
        );
        let topology = client.result("recant/spatialTopology", doc(URI));
        assert_eq!(
            field(field(&topology, "law_l13"), "valid"),
            &Json::Bool(true)
        );
        let rows = field(&topology, &format!("{kind}s")).array().unwrap();
        assert!(rows.iter().any(|row| field(row, "name").str() == Some(new)));
        let endpoints = field(&topology, "endpoints").array().unwrap();
        let items = lenses(&mut client, &text);
        let labels = hints(&mut client, &text, 0, text.len());
        assert!(
            items
                .iter()
                .any(|item| field(item, "data").get(kind).and_then(Json::str) == Some(new))
        );
        assert_eq!(field(&endpoints[0], "to").str(), Some("Integrator"));
        assert_eq!(field(&endpoints[1], "from").str(), Some("Integrator"));
        assert!(title(&items[5]).starts_with("Emitter -> Integrator"));
        assert_eq!(labels.len(), 9);
        for (index, (offset, label)) in labels.iter().enumerate() {
            let marker = match index {
                1 => "send ",
                2 => "recv ",
                8 => "commit ",
                _ => continue,
            };
            let channel = if index == 8 {
                &endpoints[3]
            } else {
                &endpoints[0]
            };
            let name = field(channel, "channel").str().unwrap();
            assert!(text[..*offset].ends_with(&format!("{marker}{name}")));
            if index == 8 {
                assert_eq!(label, "Reader -> Port · Stream<u32, 1> · wdm · horizon");
            } else {
                assert_eq!(label, "Emitter -> Integrator · Stream<u32, 3> · wire");
            }
        }
        assert!(!format!("{topology:?}{items:?}{labels:?}").contains(old));
    }
    client.close();
}

#[test]
fn collisions_keywords_and_invalid_targets_return_invalid_params() {
    let mut client = started();
    assert_clean(&mut client, URI, PIPELINE);
    for (site, collision) in [
        ("Emitter", "Mixer"),
        ("Port::", "main"),
        ("Mixer::", "DEPTH"),
        ("outbox:", "ingress"),
        ("mixed,", "bus"),
    ] {
        let offset = PIPELINE.find(site).unwrap();
        for name in [
            collision,
            "region",
            "channel",
            "send",
            "recv",
            "unsend",
            "unrecv",
            "from",
            "to",
            "via",
            "at",
            "commit",
            "fn",
            "Stream",
            "0abc",
            "two words",
            "a-b",
            "",
            "_",
        ] {
            let response =
                client.request("textDocument/rename", rename(URI, PIPELINE, offset, name));
            invalid(&response);
        }
    }
    for marker in ["channel ", "send ", "rtwo", "serdes", "commit "] {
        let offset = PIPELINE.find(marker).unwrap();
        assert_eq!(
            client.result("textDocument/prepareRename", at(URI, PIPELINE, offset)),
            Json::Null
        );
        invalid(&client.request(
            "textDocument/rename",
            rename(URI, PIPELINE, offset, "valid"),
        ));
    }
    client.close();
}

#[test]
fn duplicate_declarations_are_ambiguous() {
    let mut client = started();
    let text = concat!(
        "edition \"2028\"\nregion Left {}\nregion Left {}\nregion Right {}\n",
        "channel pipe: Stream<u32, 1> from Left to Right\n",
        "channel pipe: Stream<u32, 2> from Left to Right\nfn main() {}\n",
    );
    client.open(URI, text);
    assert!(!client.published(URI, Some(1)).is_empty());
    for offset in occurrences(text, "Left")
        .into_iter()
        .chain(occurrences(text, "pipe"))
    {
        assert_eq!(
            client.result("textDocument/prepareRename", at(URI, text, offset)),
            Json::Null
        );
        invalid(&client.request("textDocument/rename", rename(URI, text, offset, "fresh")));
    }
    client.close();
}

#[test]
fn same_named_state_is_not_a_channel_reference() {
    let mut client = started();
    let text = PIPELINE
        .replace("a: u32", "ingress: u32")
        .replace("ingress, a", "ingress, ingress");
    assert_clean(&mut client, URI, &text);
    let sites = occurrences(&text, "ingress");
    check_sites(
        &mut client,
        &text,
        "ingress",
        "channel ingress",
        &[sites[1], sites[3], sites[4]],
    );
    let state = client.result("textDocument/definition", at(URI, &text, sites[2]));
    assert_eq!(
        field(&state, "range"),
        &range_between(&text, sites[0], sites[0] + 7)
    );
    assert_eq!(
        references(&mut client, &text, sites[2], false),
        [range_between(&text, sites[2], sites[2] + 7)]
    );
    let output = renamed(&mut client, &text, sites[4], "wire");
    assert_eq!(
        output,
        text.replace("ingress,", "wire,")
            .replace("channel ingress:", "channel wire:")
    );
    assert_eq!(
        renamed(&mut client, &text, sites[2], "local_value"),
        PIPELINE
            .replace("a: u32", "local_value: u32")
            .replace("ingress, a", "ingress, local_value")
    );
    client.close();
}

#[test]
fn inverse_spellings_and_incomplete_statements_recover_without_inventing_sites() {
    let text = r#"edition "2028"
region Source { a: u32; fn push() { send fifo, a; unsend fifo, a } }
region Sink { b: u32; fn pull() { recv fifo, b; unrecv fifo, b } }
channel fifo: Stream<u32, MISSING> from Source to Sink
fn main() { Source::push(); cant Sink::pull(); send unknown, a; recv "#;
    let mut client = started();
    client.open(URI, text);
    assert!(!client.published(URI, Some(1)).is_empty());
    check_sites(
        &mut client,
        text,
        "Source",
        "region Source",
        &occurrences(text, "Source"),
    );
    check_sites(
        &mut client,
        text,
        "fifo",
        "channel fifo",
        &occurrences(text, "fifo"),
    );
    let offset = text.find("unsend fifo").unwrap() + 7;
    assert_eq!(
        renamed(&mut client, text, offset, "queue"),
        text.replace("fifo", "queue")
    );
    let labels = hints(&mut client, text, 0, text.len());
    assert_eq!(labels.len(), 6);
    assert_eq!(
        labels
            .iter()
            .filter(|(_, s)| s == "Source -> Sink · Stream<u32, ?> · wire")
            .count(),
        4
    );
    let items = lenses(&mut client, text);
    assert_eq!(
        title(&items[2]),
        "Source -> Sink · Stream<u32, ?> · wire · 2 send / 2 recv · reversible"
    );
    assert_eq!(field(field(&items[2], "data"), "capacity"), &Json::Null);
    let missing = text.find("unknown").unwrap();
    invalid(&client.request("textDocument/rename", rename(URI, text, missing, "other")));
    let partial = "edition \"2028\"\nregion Broken at";
    client.did_change(URI, 2, partial);
    assert!(!client.published(URI, Some(2)).is_empty());
    assert!(hints(&mut client, partial, 0, partial.len()).is_empty());
    assert_eq!(lenses(&mut client, partial).len(), 1);
    client.close();
}

#[test]
fn earlier_editions_keep_ordinary_identifier_navigation_and_lenses() {
    for text in [
        "edition \"2026\"\nu32 unsend\nprocedure main\n unsend += 1\n",
        "edition \"2027\"\nunsend: u32\nfn main() { unsend += 1 }\n",
    ] {
        let mut client = started();
        assert_clean(&mut client, URI, text);
        assert!(hints(&mut client, text, 0, text.len()).is_empty());
        assert!(lenses(&mut client, text).is_empty());
        let use_at = text.rfind("unsend").unwrap();
        let decl = text.find("unsend").unwrap();
        let def = client.result("textDocument/definition", at(URI, text, use_at));
        assert_eq!(field(&def, "range"), &range_between(text, decl, decl + 6));
        assert_eq!(references(&mut client, text, use_at, true).len(), 2);
        assert_eq!(
            renamed(&mut client, text, decl, "unrecv"),
            text.replace("unsend", "unrecv")
        );
        client.close();
    }
}

#[test]
fn generic_calls_and_contextual_labels_do_not_alias() {
    let text = concat!(
        "edition \"2028\"\n",
        "region native at native { x: u32; fn emit<const N: u32>() { x += N; send wire, x } }\n",
        "region Sink { y: u32; fn take() { recv wire, y } }\n",
        "channel wire: Stream<u32, 2> from native to Sink via wire\n",
        "fn main() { cant native::emit::<2>(); cant Sink::take() }\n",
    );
    let mut client = started();
    assert_clean(&mut client, URI, text);
    let regions = occurrences(text, "native");
    let channels = occurrences(text, "wire");
    check_sites(
        &mut client,
        text,
        "native",
        "region native",
        &[regions[0], regions[2], regions[3]],
    );
    check_sites(&mut client, text, "wire", "channel wire", &channels[..3]);
    let output = renamed(&mut client, text, regions[2], "Producer");
    assert_eq!(
        output,
        text.replace("native", "Producer")
            .replace("at Producer", "at native")
    );
    let output = renamed(&mut client, text, channels[1], "samples");
    assert_eq!(output, text.replacen("wire", "samples", 3));
    client.close();
}

#[test]
fn misplaced_identifiers_and_invalid_positions_cannot_authorize_edits() {
    use crate::json::number;
    use crate::protocol::put;

    let mut client = started();
    let text = PIPELINE.replace("cant Reader::read()", "Reader += 1; outbox += 1");
    client.open(URI, &text);
    assert!(!client.published(URI, Some(1)).is_empty());
    for marker in ["Reader +=", "outbox +="] {
        let offset = text.find(marker).unwrap();
        let params = at(URI, &text, offset);
        assert_eq!(
            client.result("textDocument/definition", params.clone()),
            Json::Null
        );
        assert_eq!(
            client.result("textDocument/prepareRename", params),
            Json::Null
        );
        invalid(&client.request("textDocument/rename", rename(URI, &text, offset, "other")));
    }
    for line in [9, 500] {
        let mut params = rename(URI, &text, 0, "other");
        put(
            &mut params,
            "position",
            object([("line", number(line)), ("character", number(500))]),
        );
        invalid(&client.request("textDocument/rename", params));
    }
    client.close();
}
