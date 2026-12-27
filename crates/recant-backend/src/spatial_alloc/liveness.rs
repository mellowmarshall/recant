use recant_mir::spatial::ChannelOp::{self, *};
use std::collections::BTreeMap;

#[doc = "Half-open span of uses in one ownership epoch, measured in island MIR operations."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LiveRange {
    #[doc = "Virtual register number."]
    pub reg: usize,
    #[doc = "First operation that needs this word."]
    pub start: usize,
    #[doc = "One past the last use before a transfer or commit fence."]
    pub end: usize,
}

#[doc = "Use pressure is distinct from storage. Even unused inputs have permanent homes."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Liveness {
    #[doc = "Operand counts in virtual index order. Self-swaps count once."]
    pub touches: Vec<usize>,
    #[doc = "Intervals sorted by first use and register."]
    pub ranges: Vec<LiveRange>,
    #[doc = "Largest number of intersecting use intervals."]
    pub peak: usize,
}

impl Liveness {
    #[doc = "Two distinct operands interfere when any of their half-open use spans overlap."]
    pub fn interferes(&self, a: usize, b: usize) -> bool {
        let mut ends = [0, 0];
        for r in &self.ranges {
            if r.reg == a || r.reg == b {
                let i = usize::from(r.reg == b);
                if ends[1 - i] > r.start {
                    return true;
                }
                ends[i] = r.end;
            }
        }
        false
    }
}

pub(super) fn operands(op: ChannelOp) -> [Option<usize>; 2] {
    match op {
        Send { reg, .. }
        | Recv { reg, .. }
        | Unsend { reg, .. }
        | Unrecv { reg, .. }
        | AddImm { reg, .. }
        | RotlImm { reg, .. } => [Some(reg), None],
        XorReg { dst, src } => [Some(dst), Some(src)],
        SwapReg { a, b } => [Some(a), (a != b).then_some(b)],
        Commit { .. } => [None, None],
    }
}

pub(super) fn analyze(words: usize, ops: &[ChannelOp]) -> Liveness {
    let mut touches = vec![0; words];
    let mut open = BTreeMap::new();
    let mut ranges = Vec::<LiveRange>::new();
    for (pc, &op) in ops.iter().enumerate() {
        match op {
            Commit { .. } => open.clear(),
            Recv { reg, .. } | Unsend { reg, .. } => {
                open.remove(&reg);
            }
            _ => {}
        }
        for reg in operands(op).into_iter().flatten() {
            touches[reg] += 1;
            let index = *open.entry(reg).or_insert_with(|| {
                let index = ranges.len();
                ranges.push(LiveRange {
                    reg,
                    start: pc,
                    end: pc + 1,
                });
                index
            });
            ranges[index].end = pc + 1;
        }
        if let Send { reg, .. } | Unrecv { reg, .. } = op {
            open.remove(&reg);
        }
    }
    ranges.sort_unstable_by_key(|r| (r.start, r.reg));
    let mut changes = vec![0isize; ops.len() + 1];
    for range in &ranges {
        changes[range.start] += 1;
        changes[range.end] -= 1;
    }
    let mut active = 0;
    let mut peak = 0;
    for change in changes {
        active += change;
        peak = peak.max(active as usize);
    }
    Liveness {
        touches,
        ranges,
        peak,
    }
}
