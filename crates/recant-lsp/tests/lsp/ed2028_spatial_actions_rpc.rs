#![doc = "End-to-end stdio LSP tests for Edition 2028 completions and Law L13 quick-fixes."]

use crate::json::{Json, object, string};
use crate::protocol::{apply, at, doc, field, put};
use crate::queries::{
    assert_clean, completion_items, completion_labels, diag_codes, quickfix_edits, started,
    take_quickfix,
};

const URI: &str = "file:///ed2028-spatial-actions.rc";

#[test]
fn contextual_completions_cover_arch_link_endpoints_stream_and_channel_ops() {
    let mut client = started();

    for (snippet, expected) in [
        (
            "edition \"2028\"\nregion A at |",
            &["pisa", "2lal", "s2lal", "rtwo", "optical", "native"][..],
        ),
        ("edition \"2028\"\nregion A at 2|", &["2lal"]),
        ("edition \"2028\"\nregion A at s|", &["s2lal"]),
        (
            "edition \"2028\"\nregion A {}\nregion B {}\nchannel q: Stream<u32, 2> from A to B via |",
            &["wire", "hybrid_bond", "serdes", "wdm"],
        ),
        (
            "edition \"2028\"\nregion A {}\nregion B {}\nchannel q: Stream<u32, 2> from A to B via hy|",
            &["hybrid_bond"],
        ),
        (
            "edition \"2028\"\nregion Source {}\nregion Sink {}\nchannel q: Stream<u32, 2> from |",
            &["Source", "Sink"],
        ),
        (
            "edition \"2028\"\nregion Source {}\nregion Sink {}\nchannel q: Stream<u32, 2> from Source to |",
            &["Sink"],
        ),
        (
            "edition \"2028\"\nregion Source {}\nchannel q: |",
            &["Stream<T, N>"],
        ),
        (
            "edition \"2028\"\nregion Source {}\nchannel q: Str|",
            &["Stream<T, N>"],
        ),
        (
            "edition \"2028\"\nregion Source {}\nchannel q: Stream<u|",
            &["u8", "u16", "u32", "u64"],
        ),
        (
            "edition \"2028\"\nconst DEPTH = 4\nregion Source {}\nchannel q: Stream<u32, |",
            &["1", "2", "4", "8", "16", "DEPTH"],
        ),
    ] {
        let offset = snippet.find('|').unwrap();
        let text = snippet.replace('|', "");
        client.open(URI, &text);
        let labels = completion_labels(&mut client, URI, &text, offset);
        assert_eq!(labels, expected, "{snippet}");
    }

    let stream_text = "edition \"2028\"\nchannel q: ";
    client.open(URI, stream_text);
    let stream_res = client.result(
        "textDocument/completion",
        at(URI, stream_text, stream_text.len()),
    );
    let stream_item = &stream_res.array().unwrap()[0];
    assert_eq!(field(stream_item, "label").str(), Some("Stream<T, N>"));
    assert_eq!(
        field(stream_item, "insertText").str(),
        Some("Stream<${1:u32}, ${2:1}>")
    );
    assert_eq!(
        field(stream_item, "insertTextFormat").integer::<u8>(),
        Some(2)
    );

    let multi = concat!(
        "edition \"2028\"\n",
        "region Sensor at native {\n",
        "    s: u32\n",
        "    fn emit() { send | }\n",
        "}\n",
        "region Filter at rtwo {\n",
        "    v: u32\n",
        "    fn take() { recv raw, v }\n",
        "}\n",
        "channel raw: Stream<u32, 1> from Sensor to Filter via wire\n",
        "channel back: Stream<u32, 2> from Filter to Sensor via serdes\n",
        "fn main() { cant Sensor::emit(); cant Filter::take() }\n",
    );
    for (before, after, expected) in [
        ("send |", "send ", &["raw"][..]),
        ("send |", "recv ", &["back"]),
        ("send |", "commit ", &["back"]),
    ] {
        let text = multi.replace(before, after);
        let offset = text.find(after).unwrap() + after.len();
        client.open(URI, &text);
        let labels = completion_labels(&mut client, URI, &text, offset);
        assert_eq!(labels, expected, "{after}");
    }

    let outside_region = concat!(
        "edition \"2028\"\n",
        "region A { x: u32 }\n",
        "region B { y: u32 }\n",
        "channel c1: Stream<u32, 1> from A to B\n",
        "channel c2: Stream<u32, 2> from B to A\n",
        "fn helper() { send | }\n",
    );
    let outside_offset = outside_region.find('|').unwrap();
    let outside_text = outside_region.replace('|', "");
    client.open(URI, &outside_text);
    assert_eq!(
        completion_labels(&mut client, URI, &outside_text, outside_offset),
        ["c1", "c2"]
    );

    let needs_paren = "edition \"2028\"\nregion Port { fn flush() needs(|) {} }\nfn main() {}\n";
    let np_offset = needs_paren.find('|').unwrap();
    let np_text = needs_paren.replace('|', "");
    client.open(URI, &np_text);
    assert_eq!(
        completion_labels(&mut client, URI, &np_text, np_offset),
        ["Burn", "Horizon", "Memory", "Park"]
    );

    let qual_region = concat!(
        "edition \"2028\"\n",
        "region Sensor { fn emit() {} fn finish() {} }\n",
        "fn main() { cant Sensor::| }\n",
    );
    let qr_offset = qual_region.find('|').unwrap();
    let qr_text = qual_region.replace('|', "");
    client.open(URI, &qr_text);
    assert_eq!(
        completion_labels(&mut client, URI, &qr_text, qr_offset),
        ["emit", "finish"]
    );

    let commented = "edition \"2028\"\nregion A at // |\n";
    let c_offset = commented.find('|').unwrap();
    let c_text = commented.replace('|', "");
    client.open(URI, &c_text);
    let items = completion_items(&mut client, URI, &c_text, c_offset);
    assert!(
        !items
            .iter()
            .any(|(label, _)| matches!(label.as_str(), "optical" | "rtwo" | "s2lal")),
        "{items:?}"
    );

    client.close();
}

#[test]
fn quickfixes_resolve_spatial_edition_horizon_region_and_spec_diagnostics() {
    let mut client = started();

    let body = concat!(
        "/// 🧭 Café spatial header\n",
        "region Source {\n",
        "    value: u32\n",
        "    fn emit() { send output, value }\n",
        "}\n",
        "region Port at native {\n",
        "    fn flush() needs(Horizon) { commit output }\n",
        "}\n",
        "channel output: Stream<u32, 2> from Source to Port\n",
        "fn main() needs(Horizon) {\n",
        "    cant Source::emit()\n",
        "    cant Port::flush()\n",
        "}\n",
    );

    for (prefix, title) in [
        ("", "Add edition \"2028\" header"),
        ("edition \"2026\"\n", "Change edition to \"2028\""),
        ("edition \"2027\"\n", "Change edition to \"2028\""),
    ] {
        let broken = format!("{prefix}{body}");
        assert_eq!(
            diag_codes(&mut client, URI, &broken),
            ["R-SPT-001"],
            "{broken}"
        );
        let fixed = take_quickfix(&mut client, URI, &broken, title);
        assert_eq!(fixed, format!("edition \"2028\"\n{body}"));
        assert_clean(&mut client, URI, &fixed);
    }

    let full_2028 = format!("edition \"2028\"\n{body}");
    for (before, title, after) in [
        (
            "fn flush() needs(Horizon)",
            "Add `needs(Horizon)`",
            "fn flush() needs(Horizon)",
        ),
        (
            "fn flush() needs(Memory)",
            "Add `Horizon` to `needs`",
            "fn flush() needs(Memory, Horizon)",
        ),
        (
            "fn flush() needs [Memory]",
            "Add `Horizon` to `needs`",
            "fn flush() needs [Memory, Horizon]",
        ),
        (
            "fn flush() needs()",
            "Add `Horizon` to `needs`",
            "fn flush() needs(Horizon)",
        ),
    ] {
        let broken = if before == "fn flush() needs(Horizon)" {
            full_2028.replace("fn flush() needs(Horizon)", "fn flush()")
        } else {
            full_2028.replace("fn flush() needs(Horizon)", before)
        };
        assert_eq!(
            diag_codes(&mut client, URI, &broken),
            ["R-SPT-008"],
            "{broken}"
        );
        let fixed = take_quickfix(&mut client, URI, &broken, title);
        assert!(fixed.contains(after), "{fixed}");
        assert_clean(&mut client, URI, &fixed);
    }

    let chained_broken = format!(
        "edition \"2027\"\n{}",
        body.replace("fn flush() needs(Horizon)", "fn flush()")
            .replace("fn main() needs(Horizon)", "fn main() needs []")
    );
    assert_eq!(diag_codes(&mut client, URI, &chained_broken), ["R-SPT-001"]);
    let step1 = take_quickfix(
        &mut client,
        URI,
        &chained_broken,
        "Change edition to \"2028\"",
    );
    assert_eq!(diag_codes(&mut client, URI, &step1), ["R-SPT-008"]);
    let step2 = take_quickfix(&mut client, URI, &step1, "Add `needs(Horizon)`");
    assert_eq!(diag_codes(&mut client, URI, &step2), ["R-EFF-001"]);
    let step3 = take_quickfix(&mut client, URI, &step2, "Add `Horizon` to `needs`");
    assert_clean(&mut client, URI, &step3);

    let typo_region = full_2028.replace("to Port", "to Prt");
    assert_eq!(diag_codes(&mut client, URI, &typo_region), ["R-SPT-002"]);
    let fixed_typo = take_quickfix(&mut client, URI, &typo_region, "Replace `Prt` with `Port`");
    assert_clean(&mut client, URI, &fixed_typo);

    let missing_region = concat!(
        "edition \"2028\"\n",
        "region Alpha {}\n",
        "channel q: Stream<u32, 2> from Alpha to MissingIsland\n",
        "fn main() {}\n",
    );
    assert_eq!(diag_codes(&mut client, URI, missing_region), ["R-SPT-002"]);
    let scaffolded = take_quickfix(
        &mut client,
        URI,
        missing_region,
        "Declare region `MissingIsland`",
    );
    assert!(
        scaffolded.contains("region MissingIsland {\n}"),
        "{scaffolded}"
    );
    assert_clean(&mut client, URI, &scaffolded);

    for (from, to, title) in [
        ("at native", "at natve", "Replace `natve` with `native`"),
        ("at native", "at NATIVE", "Replace `NATIVE` with `native`"),
        ("to Port", "to Port via wmd", "Replace `wmd` with `wdm`"),
        (
            "to Port",
            "to Port via hybridbond",
            "Replace `hybridbond` with `hybrid_bond`",
        ),
        (
            "Stream<u32, 2>",
            "Stream<u32, 0>",
            "Set channel capacity to 1",
        ),
    ] {
        let broken = full_2028.replace(from, to);
        assert_eq!(
            diag_codes(&mut client, URI, &broken),
            ["R-SPT-003"],
            "{broken}"
        );
        let fixed = take_quickfix(&mut client, URI, &broken, title);
        assert_clean(&mut client, URI, &fixed);
    }

    let no_fix_bad = full_2028.replace("at native", "at impossible_arch");
    assert_eq!(diag_codes(&mut client, URI, &no_fix_bad), ["R-SPT-003"]);
    assert!(quickfix_edits(&mut client, URI, &no_fix_bad).is_empty());

    let mut did_change_src = full_2028.replace("fn flush() needs(Horizon)", "fn flush()");
    client.open(URI, &did_change_src);
    let diags = client.published(URI, Some(1));
    assert_eq!(diags.len(), 1);
    assert_eq!(field(&diags[0], "code").str(), Some("R-SPT-008"));
    let mut params = doc(URI);
    put(&mut params, "range", field(&diags[0], "range").clone());
    put(
        &mut params,
        "context",
        object([
            ("only", Json::Array(vec![string("quickfix")])),
            ("diagnostics", Json::Array(diags)),
        ]),
    );
    let actions = client.result("textDocument/codeAction", params);
    let edit_action = actions
        .array()
        .unwrap()
        .iter()
        .find(|a| a.get("edit").is_some())
        .unwrap();
    did_change_src = apply(
        &did_change_src,
        field(field(field(edit_action, "edit"), "changes"), URI),
    );
    client.did_change(URI, 2, &did_change_src);
    assert!(client.published(URI, Some(2)).is_empty());

    client.close();
}

#[test]
fn declaring_a_missing_region_preserves_the_edition_and_module_header() {
    let mut client = started();
    let tail = "channel q: Stream<u32, 2> from Alpha to Missing; fn main() {}\n";
    for (head, gap, insertion) in [
        (
            "edition \"2028\"; region Alpha {}; ",
            "",
            "\nregion Missing {\n}\n",
        ),
        (
            "edition \"2028\"\nconst DEPTH = 4; region Alpha {}; ",
            "",
            "\nregion Missing {\n}\n",
        ),
        (
            "edition \"2028\"\nregion Alpha {}\n",
            "  ",
            "region Missing {\n}\n\n",
        ),
    ] {
        let text = format!("{head}{gap}{tail}");
        assert_eq!(diag_codes(&mut client, URI, &text), ["R-SPT-002"]);
        let edits = quickfix_edits(&mut client, URI, &text);
        let [(title, fixed)] = edits.as_slice() else {
            panic!("unexpected edits: {edits:?}");
        };
        assert_eq!(title, "Declare region `Missing`");
        assert_eq!(fixed, &format!("{head}{insertion}{gap}{tail}"));
        assert_clean(&mut client, URI, fixed);
    }
    client.close();
}

#[test]
fn invalid_specs_repair_digit_led_architectures_and_zero_literals() {
    let mut client = started();
    let source = concat!(
        "edition \"2028\"\n",
        "region Alpha at 2lal {}\n",
        "region Beta {}\n",
        "channel q: Stream<u32, 1> from Alpha to Beta\n",
        "fn main() {}\n",
    );
    for (typo, code) in [
        ("2la", "R-SPT-003"),
        ("2LAL", "R-SPT-003"),
        ("2lall", "R-SYN-001"),
    ] {
        let text = source.replace("2lal", typo);
        assert_eq!(diag_codes(&mut client, URI, &text), [code], "{typo}");
        let title = format!("Replace `{typo}` with `2lal`");
        let fixed = take_quickfix(&mut client, URI, &text, &title);
        assert_eq!(fixed, source);
        assert_clean(&mut client, URI, &fixed);
    }
    let separate_word = source.replace("2lal", "2lal l");
    assert!(quickfix_edits(&mut client, URI, &separate_word).is_empty());
    for zero in ["0x0", "0b0", "0_0"] {
        let text = source.replace("1>", &format!("{zero}>"));
        assert_eq!(diag_codes(&mut client, URI, &text), ["R-SPT-003"]);
        let fixed = take_quickfix(&mut client, URI, &text, "Set channel capacity to 1");
        assert_eq!(fixed, source);
        assert_clean(&mut client, URI, &fixed);
    }
    client.close();
}
