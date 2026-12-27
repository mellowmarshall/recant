use super::*;
use recant_emu::spatial_debug::*;
use std::process::Command;

#[path = "../../../examples/spatial_time_travel/scenarios.rs"]
mod scenarios;

#[test]
fn every_legal_checkpoint_pair_matches_independent_forward_execution() {
    let reports = scenarios::run().unwrap();
    assert_eq!(reports.len(), 16);
    for ((report, pairs), (policy, expected)) in
        reports
            .iter()
            .zip([55, 105, 3003, 31].into_iter().flat_map(|count| {
                SchedulePolicy::ALL
                    .into_iter()
                    .map(move |policy| (policy, count))
            }))
    {
        assert_eq!((report.policy, *pairs), (policy, expected));
        assert_eq!(report.legs[0].stop, report.legs[2].stop);
        let last = report.legs.last().unwrap();
        if report.name == "Commit horizon" {
            assert_eq!(
                (last.stop.tick, &last.stop.reason),
                (4, &StopReason::HorizonFence)
            );
            assert!(report.legs[4].diff.channels.is_empty());
        } else {
            assert_eq!(
                (last.stop.tick, &last.stop.reason),
                (0, &StopReason::ReachedStart)
            );
        }
    }
}

fn change<K, V>(key: K, before: V, after: V) -> Change<K, V> {
    Change { key, before, after }
}

#[test]
fn arbitrary_tick_diffs_retain_br_park_ram_and_register_changes_in_both_orders() {
    let mut spec = pair(vec![], vec![]);
    spec.islands[0] = island(
        A,
        ".data 0, 7\nADDI r1, 4\nEXCH r1, [r0]\nPARK r2\nBRA dest\nHALT\ndest: CBRA -2\nHALT",
        vec![RunUntilHalt],
    );
    let mut s = Session::new(&spec, RR).unwrap();
    s.step_forward(1).unwrap();
    let x = s.snapshot();
    s.step_forward(3).unwrap();
    let y = s.snapshot();
    let forward = x.diff(&y);
    assert_eq!((forward.from, forward.to), (1, 4));
    assert_eq!(forward.pcs, [change(A, 1, 5)]);
    assert_eq!(forward.branches, [change(A, 0, 2)]);
    assert_eq!(forward.registers, [change((A, 1), 4, 7)]);
    assert_eq!(forward.parks, [change((A, 2), 0, PEAK)]);
    assert_eq!(forward.memory, [change((A, 0), 7, 4)]);
    assert!(forward.channels.is_empty() && forward.halted.is_empty());
    let backward = y.diff(&x);
    assert_eq!((backward.from, backward.to), (4, 1));
    assert_eq!(backward.memory, [change((A, 0), 4, 7)]);
    assert_eq!(backward.registers, [change((A, 1), 7, 4)]);
    s.step_backward(3).unwrap();
    assert_eq!(s.snapshot(), x);
    assert_eq!(
        s.snapshot().diff(&x),
        SnapshotDiff {
            from: 1,
            to: 1,
            ..SnapshotDiff::default()
        }
    );
}

#[test]
fn zero_word_moves_and_index_only_changes_are_not_elided() {
    let mut spec = pair(vec![send(1)], vec![recv(1)]);
    spec.channels[0].capacity = 2;
    let mut session = Session::new(&spec, RR).unwrap();
    let initial = session.snapshot();
    session.step_forward(1).unwrap();
    let sent = session.snapshot();
    session.step_forward(1).unwrap();
    let end = session.snapshot();
    let diff = initial.diff(&sent);
    assert!(diff.registers.is_empty());
    assert_eq!(diff.channels.len(), 1);
    let Change { key, before, after } = &diff.channels[0];
    assert_eq!(*key, AB);
    assert_eq!(before.fifo.slots, after.fifo.slots);
    assert_eq!((before.fifo.len, after.fifo.len), (0, 1));
    assert_eq!(after.fifo.words().collect::<Vec<_>>(), [0]);
    let diff = sent.diff(&end);
    assert_eq!(diff.halted, [change(B, false, true)]);
    assert_eq!(diff.channels[0].after.fifo.head, 1);
    assert_eq!(diff.channels[0].after.fifo.tail(), 1);
    assert_eq!(diff.channels[0].after.fifo.len, 0);
}

#[test]
fn trace_export_escapes_labels_and_encodes_typed_events_and_complete_rings() {
    let spec = networks::linear();
    let mut s = Session::new(&spec, RR).unwrap();
    let mut report = DebugReport::new("<tag>|&[]!*_~`\\\"\n\u{0}\u{1f}λ", RR);
    s.watch(Watch::IslandPc { island: 1, pc: 1 });
    s.watch(Watch::RegisterValue {
        island: 1,
        reg: 1,
        value: 9,
    });
    let stall = s.watch(Watch::ChannelStall { channel: 1 });
    let transfer = s.watch(Watch::ChannelTransfer {
        channel: 1,
        word: Some(9),
    });
    let mut at = s.snapshot();
    for i in 0..3 {
        let stop = s.run_until(30).unwrap();
        let next = s.snapshot();
        report.record(&at, stop, &next);
        at = next;
        s.set_enabled(stall, false);
        if i == 1 {
            s.set_enabled(transfer, false);
        }
    }
    let md = report.to_markdown();
    assert!(md.contains("&lt;tag&gt;&#124;&amp;&#91;&#93;&#33;"));
    assert!(md.contains("RAM0 7 → 9"));
    assert!(!md.chars().any(|c| c.is_control() && c != '\n'));
    let json = report.to_json();
    assert_eq!(report.to_json(), json);
    assert_eq!(report.to_markdown(), md);
    let check = r#"
import json, sys
def unique(pairs):
    assert len(dict(pairs)) == len(pairs)
    return dict(pairs)
def reject(value):
    raise ValueError(value)
trace = json.loads(sys.argv[1], object_pairs_hook=unique, parse_constant=reject)
assert trace['name'] == '<tag>|&[]!*_~`\\\"\n\0\x1fλ'
first, sent, end = trace['legs']
assert first['direction'] == 'Forward' and first['tick'] == 1
assert [h['event'] for h in first['hits']] == ['Pc', 'Register', 'Stall']
assert first['hits'][2]['condition'] == 'Empty' and first['hits'][2]['island'] == 2
assert sent['hits'] == [dict(id=3, island=1, channel=1, event='Send', word=9)]
assert sent['diff']['channels'][0]['after'] == dict(
    slots=[9,0], head=0, tail=1, len=1, words=[9], stalls=3,
    committed=False, receipts=[], receipt_limit=0)
assert end['reason'] == 'Halted' and end['hits'] == []
assert end['diff']['memory'] == [dict(island=2, address=0, before=7, after=9)]
assert end['diff']['registers'] == [dict(island=2, reg=1, before=0, after=4)]
"#;
    assert!(
        Command::new("python3")
            .args(["-I", "-c", check, &json])
            .status()
            .unwrap()
            .success()
    );
}
