use super::renames::renamed;
use super::{PIPELINE, URI, check_sites, hints, lenses, occurrences, title};
use crate::protocol::{at, field};
use crate::queries::{assert_clean, range_between, started};

#[test]
fn incomplete_transfers_leave_the_next_state_update_alone() {
    for (op, channel, state) in [
        ("send", "ingress", "ingress"),
        ("recv", "ingress", "ingress"),
        ("commit", "outbox", "outbox"),
        ("send", "ingress", "a"),
    ] {
        let text = format!(
            r#"edition "2028"
region Emitter {{
    {state}: u32
    fn emit() {{
        {op}
        {state} += 1
    }}
}}
region Mixer {{ v: u32; fn step() {{ recv {channel}, v }} }}
channel {channel}: Stream<u32, 1> from Emitter to Mixer
fn main() {{ cant Emitter::emit(); cant Mixer::step() }}
"#
        );
        let mut client = started();
        client.open(URI, &text);
        assert!(!client.published(URI, Some(1)).is_empty());
        let decl = text.find(&format!("{state}: u32")).unwrap();
        let update = text.find(&format!("{state} +=")).unwrap();
        let def = client.result("textDocument/definition", at(URI, &text, update));
        assert_eq!(
            field(&def, "range"),
            &range_between(&text, decl, decl + state.len())
        );
        assert_eq!(
            renamed(&mut client, &text, update, "value"),
            text.replace(&format!("{state}: u32"), "value: u32")
                .replace(&format!("{state} +="), "value +=")
        );
        let channel_decl = text.find(&format!("{channel}: Stream")).unwrap();
        assert_eq!(
            renamed(&mut client, &text, channel_decl, "queue"),
            text.replace(&format!("recv {channel},"), "recv queue,")
                .replace(&format!("channel {channel}:"), "channel queue:")
        );
        let end = update + state.len();
        assert!(hints(&mut client, &text, end, end).is_empty());
        assert_eq!(
            title(&lenses(&mut client, &text)[2]),
            "Emitter -> Mixer · Stream<u32, 1> · wire · 0 send / 1 recv · reversible"
        );
        client.close();
    }
}

#[test]
fn recovery_requires_a_channel_continuation() {
    let text = r#"edition "2028"
region Left { x: u32; fn emit() {
    send pipe += 1; recv pipe -= 1; send pipe ^= 1; recv pipe = x
    send pipe <=> x; send pipe.x; recv pipe[0]; send pipe(); recv pipe::x; send pipe: u32
    unsend
    pipe;
    unrecv
    pipe;
    send
    pipe;
    recv
    pipe
} }
region Right {}
channel pipe: Stream<u32, 1> from Left to Right
fn main() {}
"#;
    let mut client = started();
    client.open(URI, text);
    assert!(!client.published(URI, Some(1)).is_empty());
    let decl = text.find("pipe: Stream").unwrap();
    assert_eq!(
        renamed(&mut client, text, decl, "queue"),
        text.replace("channel pipe", "channel queue")
    );
    assert_eq!(
        title(&lenses(&mut client, text)[2]),
        "Left -> Right · Stream<u32, 1> · wire · 0 send / 0 recv · reversible"
    );
    client.close();
}

#[test]
fn multiline_transfers_keep_their_channel_sites() {
    let text = PIPELINE
        .replace("send ingress", "send\n  ingress")
        .replace("recv ingress", "recv\n  ingress")
        .replace("commit outbox", "commit\n  outbox");
    let mut client = started();
    assert_clean(&mut client, URI, &text);
    for name in ["ingress", "outbox"] {
        let sites = occurrences(&text, name);
        check_sites(&mut client, &text, name, &format!("channel {name}"), &sites);
        assert_eq!(
            renamed(&mut client, &text, sites[0], "queue"),
            text.replace(name, "queue")
        );
    }
    let labels = hints(&mut client, &text, 0, text.len());
    assert_eq!(
        labels[1],
        (
            text.find("ingress, a").unwrap() + 7,
            "Emitter -> Mixer · Stream<u32, 3> · wire".to_owned()
        )
    );
    let items = lenses(&mut client, &text);
    assert!(title(&items[5]).ends_with("1 send / 1 recv · reversible"));
    assert!(title(&items[8]).ends_with("commit horizon"));
    client.close();
}

#[test]
fn duplicate_channels_use_the_first_route_for_hints() {
    let text = PIPELINE.replace("DEPTH + 1", "3").replace(
        "channel mixed:",
        "channel ingress: Stream<u32, 9> from Emitter to Mixer via wdm\nchannel mixed:",
    );
    let mut client = started();
    client.open(URI, &text);
    assert!(!client.published(URI, Some(1)).is_empty());
    let end = text.find("ingress, a").unwrap() + 7;
    assert_eq!(
        hints(&mut client, &text, end, end),
        [(end, "Emitter -> Mixer · Stream<u32, 3> · wire".to_owned())]
    );
    client.close();
}
