use crate::zeros::SlotIndex;
use recant_mir::ir::{Block, Instr, Proc};

pub(super) struct BlockWrites {
    first_write: Vec<usize>,
    last_write_end: Vec<usize>,
}

impl BlockWrites {
    pub(super) fn of_proc(p: &Proc) -> Vec<Option<BlockWrites>> {
        let mut slots = SlotIndex::default();
        p.blocks
            .iter()
            .map(|blk| BlockWrites::of(blk, &mut slots))
            .collect()
    }

    fn of(blk: &Block, slots: &mut SlotIndex) -> Option<BlockWrites> {
        if blk.body.iter().any(|i| matches!(i, Instr::Call { .. })) {
            return None;
        }
        slots.reset(blk.head.values());
        let n = slots.as_slice().len();
        let mut first_write = vec![usize::MAX; n];
        let mut last_write_end = vec![0usize; n];
        for (j, instr) in blk.body.iter().enumerate() {
            slots.step_written(instr).for_each(|x| {
                if first_write[x] == usize::MAX {
                    first_write[x] = j;
                }
                last_write_end[x] = j + 1;
            });
        }
        for (i, (a, b)) in slots.as_slice().iter().zip(blk.tail.values()).enumerate() {
            if *a != b {
                last_write_end[i] = usize::MAX;
            }
        }
        Some(BlockWrites {
            first_write,
            last_write_end,
        })
    }

    #[inline]
    pub(super) fn written_through(&self, slot: usize) -> bool {
        self.last_write_end.get(slot).is_some_and(|&e| e > 0)
    }

    #[inline]
    pub(super) fn written_before(&self, slot: usize, j: usize) -> bool {
        self.first_write.get(slot).is_some_and(|&f| f < j)
    }

    #[inline]
    pub(super) fn written_from(&self, slot: usize, j: usize) -> bool {
        self.last_write_end.get(slot).is_some_and(|&e| e > j)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use recant_mir::ir::{Dir, Expr, Link, UpdateOp, Value, Values};

    fn upd(dst: u32, src: u32) -> Instr {
        Instr::Update {
            op: UpdateOp::Add,
            dst: Value(dst),
            src: Value(src),
            e: Expr::Lit(1),
        }
    }

    #[test]
    fn block_writes_strict_before_and_from_boundaries() {
        let blk = Block {
            head: Link::Ends(Values::from([Value(0), Value(1), Value(2)])),
            body: vec![upd(10, 0), upd(11, 1), upd(12, 10)],
            tail: Link::Ends(Values::from([Value(12), Value(11), Value(2)])),
        };
        let mut slots = SlotIndex::default();
        let bw = BlockWrites::of(&blk, &mut slots).expect("no call");

        assert!(bw.written_through(0));
        assert!(!bw.written_before(0, 0));
        assert!(bw.written_before(0, 1));
        assert!(bw.written_from(0, 2));
        assert!(!bw.written_from(0, 3));

        assert!(bw.written_through(1));
        assert!(!bw.written_before(1, 0));
        assert!(!bw.written_before(1, 1));
        assert!(bw.written_before(1, 2));
        assert!(bw.written_from(1, 0));
        assert!(bw.written_from(1, 1));
        assert!(!bw.written_from(1, 2));

        assert!(!bw.written_through(2));
        assert!(!bw.written_before(2, 0));
        assert!(!bw.written_before(2, 2));
        assert!(!bw.written_from(2, 0));
        assert!(!bw.written_from(2, 2));

        assert!(!bw.written_through(3));
        assert!(!bw.written_before(3, 1));
        assert!(!bw.written_from(3, 0));
    }

    #[test]
    fn block_writes_empty_body_tail_mismatch_and_call() {
        let mut slots = SlotIndex::default();
        let empty_mismatch = Block {
            head: Link::Ends(Values::from([Value(0), Value(1)])),
            body: Vec::new(),
            tail: Link::Ends(Values::from([Value(0), Value(9)])),
        };
        let bw = BlockWrites::of(&empty_mismatch, &mut slots).expect("no call");
        assert!(!bw.written_through(0));
        assert!(!bw.written_before(0, 0));
        assert!(!bw.written_from(0, 0));
        assert!(bw.written_through(1));
        assert!(!bw.written_before(1, 0));
        assert!(bw.written_from(1, 0));

        let with_call = Block {
            head: Link::Ends(Values::from([Value(0)])),
            body: vec![Instr::Call {
                dir: Dir::Forward,
                proc: 0,
                args: Values::from([Value(0)]),
                results: Values::from([Value(1)]),
            }],
            tail: Link::Ends(Values::from([Value(1)])),
        };
        assert!(BlockWrites::of(&with_call, &mut slots).is_none());
    }
}
