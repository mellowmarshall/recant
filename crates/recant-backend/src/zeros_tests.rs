use super::*;
use recant_mir::ir::{Dir, Expr, UpdateOp};

fn assert_parity(idx: &SlotIndex, extra: &[Value]) {
    let slice = idx.as_slice();
    for (i, &v) in slice.iter().enumerate() {
        assert_eq!(idx.at(i), v);
    }
    for &v in slice.iter().chain(extra.iter()) {
        let want = slice.iter().position(|w| *w == v);
        assert_eq!(idx.position(v), want, "position({v:?})");
        assert_eq!(idx.reg(v), want.unwrap_or(0), "reg({v:?})");
    }
}

#[test]
fn slot_index_single_multi_many_and_overlapping_runs() {
    let mut idx = SlotIndex::default();
    let probes = [0, 1, 2, 9, 12, 18, 50, 99, u32::MAX].map(Value);

    let single: Values = (10..18).map(Value).collect();
    idx.reset(&single);
    assert!(idx.use_runs && !idx.has_dups);
    assert_parity(&idx, &probes);
    idx.set(2, Value(50));
    idx.set(2, Value(50));
    idx.set(5, Value(12));
    idx.set(5, Value(60));
    assert!(!idx.has_dups);
    assert_parity(&idx, &probes);

    let multi = [100, 101, 102, 10, 11, 12, 50, 51, 200, 201].map(Value);
    idx.reset(&Values::from(multi));
    assert!(idx.use_runs && !idx.has_dups);
    assert_parity(&idx, &probes);
    idx.set(0, Value(300));
    idx.set(4, Value(100));
    assert_parity(&idx, &probes);

    let many: Values = (0..10).map(|k| Value(k * 10)).collect();
    idx.reset(&many);
    assert!(!idx.use_runs && !idx.has_dups);
    assert_parity(&idx, &probes);
    idx.set(3, Value(999));
    idx.set(7, Value(30));
    assert_parity(&idx, &probes);

    let overlap = [0, 1, 2, 1, 2, 3].map(Value);
    idx.reset(&Values::from(overlap));
    assert!(!idx.use_runs && idx.has_dups);
    assert_eq!(idx.position(Value(1)), Some(1));
    assert_parity(&idx, &probes);
    idx.set(1, Value(9));
    assert_eq!(idx.position(Value(1)), Some(3));
    assert_parity(&idx, &probes);
    idx.set(3, Value(10));
    assert_eq!(idx.position(Value(1)), None);
    assert_parity(&idx, &probes);
}

#[test]
fn slot_index_duplicate_set_preserves_first_occurrence_parity() {
    let mut idx = SlotIndex::default();
    let probes = [0, 1, 2].map(Value);

    idx.reset(&Values::from([Value(0), Value(0)]));
    assert!(idx.has_dups);
    assert_eq!(idx.position(Value(0)), Some(0));
    idx.set(0, Value(1));
    assert_eq!(idx.position(Value(0)), Some(1));
    assert_eq!(idx.position(Value(1)), Some(0));
    assert_parity(&idx, &probes);

    idx.reset(&Values::from([Value(0), Value(1)]));
    assert!(idx.use_runs && !idx.has_dups);
    idx.set(1, Value(0));
    assert!(idx.has_dups);
    assert_eq!(idx.position(Value(0)), Some(0));
    assert_eq!(idx.position(Value(1)), None);
    assert_parity(&idx, &probes);
    idx.set(0, Value(2));
    assert_eq!(idx.position(Value(0)), Some(1));
    assert_parity(&idx, &probes);

    idx.reset(&Values::from([Value(4), Value(5)]));
    assert!(idx.use_runs && !idx.has_dups);
    assert_parity(&idx, &probes);
}

#[test]
fn slot_index_step_written_matches_linear_on_update_swap_and_call() {
    let init = Values::from([Value(0), Value(1), Value(2)]);
    let mut idx = SlotIndex::default();
    idx.reset(&init);
    let mut linear = init.to_vec();
    let probes = [0, 1, 2, 10, 11, 12, 30, 99].map(Value);

    let instrs = [
        Instr::Update {
            op: UpdateOp::Add,
            dst: Value(10),
            src: Value(1),
            e: Expr::Lit(1),
        },
        Instr::Swap {
            dst: (Value(11), Value(12)),
            src: (Value(0), Value(2)),
        },
        Instr::Swap {
            dst: (Value(13), Value(14)),
            src: (Value(10), Value(99)),
        },
        Instr::Call {
            dir: Dir::Forward,
            proc: 0,
            args: Values::from([Value(11), Value(10), Value(12)]),
            results: Values::from([Value(30), Value(31), Value(32)]),
        },
    ];
    let want_w = [
        Written::One(1),
        Written::Two(0, 2),
        Written::One(1),
        Written::All,
    ];
    for (instr, expected) in instrs.iter().zip(want_w) {
        assert_eq!(idx.written(instr), expected);
        let got = idx.step_written(instr);
        assert_eq!(got, expected);
        step_slots(instr, &mut linear);
        assert_eq!(idx.as_slice(), linear.as_slice());
        assert_parity(&idx, &probes);
    }
}

#[test]
fn post_block_handles_unsorted_and_duplicate_zero_in() {
    use recant_mir::ir::{Block, Link, Proc};
    use std::sync::Arc;

    let blk = Block {
        head: Link::Ends(Values::from([
            Value(0),
            Value(1),
            Value(2),
            Value(3),
            Value(4),
        ])),
        body: vec![Instr::Update {
            op: UpdateOp::Add,
            dst: Value(10),
            src: Value(2),
            e: Expr::Lit(1),
        }],
        tail: Link::Ends(Values::from([
            Value(0),
            Value(1),
            Value(10),
            Value(3),
            Value(4),
        ])),
    };
    let proc = Proc {
        borrowed: Vec::new(),
        name: "p".to_string(),
        blocks: vec![Arc::new(blk)],
    };
    assert_eq!(post_block(&proc, 0, &[4, 2, 0, 4, 2, 1]), vec![0, 1, 4]);
    assert_eq!(post_block(&proc, 0, &[0, 1, 2, 4]), vec![0, 1, 4]);
    assert_eq!(post_block(&proc, 0, &[3, 3]), vec![3]);
    assert_eq!(post_block(&proc, 0, &[]), Vec::<usize>::new());
}
