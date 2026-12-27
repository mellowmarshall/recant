use super::parity::{Counts, FIXTURES, compare, compile, exercise};
use recant_mir::spatial::{ChannelId, LinkKind, SchedulePolicy, SpatialError, cost, exec_forward};
use recant_mir::spatial_ast::SpatialAstError;
use recant_mir::wf;

const ARITHMETIC: &str = r#"edition "2028"
region Source at pisa {
    x: u32
    y: u32
    fn mix() {
        x += y
        y -= 37
        x ^= 2863311530
        y rotl= 7
        x <=> y
        y rotr= 13
        x -= y
        y ^= x
    }
    fn produce() {
        cant mix()
        send words, x
        send words, y
    }
}
region Relay at native {
    r: u32
    fn forward() {
        recv words, r
        r += 3
        send items, r
    }
}
region Sink at optical {
    a: u32
    b: u32
    fn take() {
        recv items, a
        recv items, b
    }
}
channel words: Stream<u32, 2> from Source to Relay via serdes
channel items: Stream<u32, 5> from Relay to Sink via hybrid_bond
fn main() {
    cant Source::produce()
    cant Relay::forward()
    cant Relay::forward()
    cant Sink::take()
}"#;

#[test]
fn local_calls_swaps_rotates_and_repeated_transfers() {
    let (p, counts) = exercise(ARITHMETIC, 2);
    assert_eq!((counts.forward, counts.reversed), (160, 640));
    assert_eq!(
        p.call_order,
        [
            "Source::produce",
            "Relay::forward",
            "Relay::forward",
            "Sink::take"
        ]
    );
    assert_eq!(p.program.topology.regions[0].local_words, 5);
    assert_eq!(p.channel_layout[&ChannelId(1)].peak, 2);
    assert_eq!(p.channel_layout[&ChannelId(1)].words, 2);
    let cost = cost::report(&p.program).unwrap();
    assert_eq!(cost.total_words, 4);
    assert_eq!(cost.links[0].link, LinkKind::SerDes);
    assert_eq!(cost.links[1].link, LinkKind::HybridBond);
}

pub const SCALAR: &str = r#"edition "2028"
region A { x: u32 fn put() { send q, x } }
region B { y: u32 fn get() { recv q, y } }
channel q: Stream<u32, 3> from A to B
fn main() { cant A::put(); cant B::get() }"#;

#[test]
fn self_qualified_transfers_reverse_under_every_policy_pair() {
    let src = r#"edition "2028"
region A { x: u32 fn put() { send q, A::x } }
region B { y: u32 fn get() { recv q, B::y } }
channel q: Stream<u32, 3> from A to B
fn main() { cant A::put(); cant B::get() }"#;
    let (qualified, counts) = exercise(src, 1);
    assert_eq!(qualified, compile(SCALAR).0);
    assert_eq!(
        (counts.inputs, counts.forward, counts.reversed),
        (40, 160, 640)
    );
}

#[test]
fn skip_in_main_preserves_the_transfer_trace() {
    let src = SCALAR.replace("cant B::get()", "skip; cant B::get(); skip");
    let (p, counts) = exercise(&src, 1);
    assert_eq!(p, compile(SCALAR).0);
    assert_eq!((counts.forward, counts.reversed), (160, 640));
}

#[test]
fn single_word_widths_preserve_bits_and_refuse_loss() {
    for (ty, bits) in [
        ("bool", 1),
        ("u8", 8),
        ("i8", 8),
        ("u16", 16),
        ("i16", 16),
        ("i32", 32),
        ("u32", 32),
        ("q16", 32),
    ] {
        let (p, module) = compile(&SCALAR.replace("u32", ty));
        let checked = wf::check(&module).unwrap();
        let max = u32::MAX >> (32 - bits);
        assert_eq!(p.program.topology.channels[0].word_bits, bits);
        let mut counts = Counts::default();
        for value in [0, 1, max / 2, max / 2 + 1, max] {
            let flat = [value, 0, 2, 2, 0, 0, 0, 0];
            compare(&p, &checked, &flat, None, &mut counts);
        }
        assert_eq!((counts.forward, counts.reversed), (20, 80));
        if let Some(wide) = max.checked_add(1) {
            let state = p.initial_state(&[wide, 0, 0, 0, 0, 0, 0, 0]).unwrap();
            for policy in SchedulePolicy::ALL {
                assert_eq!(
                    exec_forward(&p.program, &state, policy),
                    Err(SpatialError::WordTooWide(ChannelId(0), wide))
                );
            }
        }
    }
}

#[test]
fn wrapped_resident_tokens_and_store_validation() {
    let (p, module) = compile(SCALAR);
    let checked = wf::check(&module).unwrap();
    let start = [7, 0, 2, 1, 2, 22, 0, 11];
    let state = p.initial_state(&start).unwrap();
    assert_eq!(state.channels[&ChannelId(0)], [11, 22]);
    let mut counts = Counts::default();
    compare(&p, &checked, &start, None, &mut counts);
    let run = exec_forward(&p.program, &state, SchedulePolicy::ProducerFirst).unwrap();
    assert_eq!(
        p.final_store(&start, &run).unwrap(),
        [0, 11, 0, 2, 2, 22, 7, 0]
    );
    for bad in [
        &start[..7],
        &[7, 0, 3, 1, 2, 22, 0, 11],
        &[7, 0, 2, 0, 2, 22, 0, 11],
        &[7, 0, 2, 1, 2, 22, 9, 11],
        &[7, 0, 2, 0, 4, 22, 0, 11],
    ] {
        assert!(matches!(
            p.initial_state(bad),
            Err(SpatialAstError::InvalidStore)
        ));
    }
}

#[test]
fn repeated_horizons_use_receipts_in_source_order() {
    let src = r#"edition "2028"
region S {
    x: u32
    y: u32
    z: u32
    fn put() { send a, x; send b, y; send a, z }
}
region U { fn take() needs(Horizon) { commit a } }
region V { fn take() needs(Horizon) { commit b } }
channel a: Stream<u32, 2> from S to U
channel b: Stream<u32, 1> from S to V
fn main() needs(Horizon) {
    cant S::put()
    cant U::take()
    cant V::take()
    cant U::take()
}"#;
    let (p, counts) = exercise(src, 3);
    assert_eq!((counts.forward, counts.refused), (160, 640));
    assert_eq!(p.commit_order, [ChannelId(0), ChannelId(1), ChannelId(0)]);
    let (p, _) = compile(FIXTURES[3].1);
    assert_eq!(p.channel_layout[&ChannelId(0)].receipts, Some((4, 8..9)));
    for bad in [4, 5, 8] {
        let mut flat = [0; 9];
        flat[bad] = 1;
        assert!(matches!(
            p.initial_state(&flat),
            Err(SpatialAstError::InvalidStore)
        ));
    }
}
