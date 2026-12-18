use recant_mir::eval::{apply, eval};
use recant_mir::ir::{BinOp, Block, Expr, FlagOp, Instr, Label, Link, Proc, Value};
use recant_mir::park::{Flag, Gives, Need, Sums};
use recant_mir::wf::ProcInfo;
use std::collections::VecDeque;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Word {
    value: Option<u32>,
    park: Option<Flag>,
}

impl Word {
    fn join(&mut self, incoming: Self) -> bool {
        let old = *self;
        if self.park != incoming.park {
            self.park = None;
        }
        if self.value != incoming.value {
            self.value = None;
        }
        *self != old
    }

    fn zero_live(self) -> bool {
        self.value == Some(0) && self.park == Some(None)
    }
}

fn slot_table_len(proc: &Proc) -> usize {
    let mut max_v = 0usize;
    let mut see = |v: Value| max_v = max_v.max(v.0 as usize + 1);
    for b in &proc.blocks {
        for v in b.head.values() {
            see(v);
        }
        for instr in &b.body {
            match instr {
                Instr::Update { dst, .. } | Instr::Flag { dst, .. } | Instr::Mem { dst, .. } => {
                    see(*dst);
                }
                Instr::Swap { dst, .. } => {
                    see(dst.0);
                    see(dst.1);
                }
                Instr::Call { results, .. } => {
                    for r in results {
                        see(r);
                    }
                }
            }
        }
    }
    max_v
}

struct BlockFlow<'a> {
    slots: &'a mut [usize],
    words: Vec<Word>,
    sums: &'a Sums,
}

impl<'a> BlockFlow<'a> {
    fn new(b: &Block, slots: &'a mut [usize], words: Vec<Word>, sums: &'a Sums) -> Self {
        for (s, v) in b.head.values().iter().enumerate() {
            slots[v.0 as usize] = s;
        }
        Self { slots, words, sums }
    }

    fn slot(&self, v: Value) -> usize {
        self.slots[v.0 as usize]
    }

    fn value(&self, e: &Expr) -> Option<u32> {
        eval(e, &|v| self.words[self.slot(v)].value)
    }

    fn step(&mut self, instr: &Instr, touched: &mut [bool], call_in: &mut Vec<Word>) {
        touched.fill(false);
        match instr {
            Instr::Update { op, src, dst, e } => {
                let s = self.slot(*src);
                touched[s] = true;
                e.each_value(&mut |v| touched[self.slot(v)] = true);
                self.words[s].value = self.words[s]
                    .value
                    .zip(self.value(e))
                    .map(|(x, y)| apply(*op, x, y));
                self.slots[dst.0 as usize] = s;
            }
            Instr::Swap { src, dst } => {
                let (a, b) = (self.slot(src.0), self.slot(src.1));
                touched[a] = true;
                touched[b] = true;
                self.words.swap(a, b);
                self.slots[dst.0.0 as usize] = a;
                self.slots[dst.1.0 as usize] = b;
            }
            Instr::Flag { op, src, dst } => {
                let s = self.slot(*src);
                touched[s] = true;
                let word = &mut self.words[s];
                word.park = Some(match op {
                    FlagOp::Park { z } => Some(*z),
                    _ => None,
                });
                match op {
                    FlagOp::Burn | FlagOp::Park { z: true } | FlagOp::Wake { z: true } => {
                        word.value = Some(0);
                    }
                    FlagOp::InExch | FlagOp::UnInExch | FlagOp::InEnd | FlagOp::UnInEnd => {
                        word.value = None;
                    }
                    _ => {}
                }
                self.slots[dst.0 as usize] = s;
            }
            Instr::Mem { src, dst, addr, .. } => {
                let s = self.slot(*src);
                touched[s] = true;
                addr.each_value(&mut |v| touched[self.slot(v)] = true);
                self.words[s].value = None;
                self.slots[dst.0 as usize] = s;
            }
            Instr::Call {
                dir,
                proc,
                args,
                results,
            } => {
                let summary = self.sums.of(*dir, *proc);
                call_in.clear();
                call_in.extend(args.iter().map(|v| self.words[self.slot(v)]));
                for (k, (v, r)) in args.iter().zip(results).enumerate() {
                    let s = self.slot(v);
                    let keeps =
                        summary.needs[k] == Need::Any && summary.gives[k] == Gives::Keeps(k);
                    touched[s] = !keeps;
                    self.words[s] = if keeps {
                        call_in[k]
                    } else {
                        let park = match summary.gives[k] {
                            Gives::Is(f) => Some(f),
                            Gives::Keeps(j) => call_in[j].park,
                        };
                        Word {
                            value: (park == Some(Some(true))).then_some(0),
                            park,
                        }
                    };
                    self.slots[r.0 as usize] = s;
                }
            }
        }
    }

    fn on_exit(slots: &[usize], base: &[Word], tail: &Link, label: Label) -> Option<Vec<Word>> {
        let mut words = base.to_vec();
        if let Link::Fork(fork) = tail
            && !refine_words(slots, &mut words, &fork.cond, fork.labels[0] == label)
        {
            return None;
        }
        Some(
            tail.values()
                .iter()
                .map(|v| words[slots[v.0 as usize]])
                .collect(),
        )
    }
}

fn refine_words(slots: &[usize], words: &mut [Word], e: &Expr, truth: bool) -> bool {
    let val = |expr: &Expr| eval(expr, &|v| words[slots[v.0 as usize]].value);
    if val(e).is_some_and(|v| (v != 0) != truth) {
        return false;
    }
    let known = match e {
        Expr::Val(v) if !truth => Some((*v, 0)),
        Expr::Not(inner) => return refine_words(slots, words, inner, !truth),
        Expr::Bin(BinOp::Eq, a, b) if truth => match (a.as_ref(), b.as_ref()) {
            (Expr::Val(v), b) => val(b).map(|x| (*v, x)).or_else(|| {
                if let Expr::Val(v) = b {
                    val(a).map(|x| (*v, x))
                } else {
                    None
                }
            }),
            (a, Expr::Val(v)) => val(a).map(|x| (*v, x)),
            _ => None,
        },
        _ => None,
    };
    if let Some((v, x)) = known {
        words[slots[v.0 as usize]].value = Some(x);
    }
    true
}

fn entries(
    proc: &Proc,
    info: &ProcInfo,
    sums: &Sums,
    index: Option<usize>,
) -> Vec<Option<Vec<Word>>> {
    let mut entries = vec![None; proc.blocks.len()];
    let n = proc.blocks[info.begin].head.values().len();
    let start: Vec<_> = (0..n)
        .map(|s| {
            let park = match index.map(|p| sums.call[p].needs[s]) {
                None => Some(None),
                Some(Need::Any) => None,
                Some(Need::Is(f)) => Some(f),
            };
            Word {
                value: (park == Some(Some(true))).then_some(0),
                park,
            }
        })
        .collect();
    entries[info.begin] = Some(start);
    let mut pending = VecDeque::from([info.begin]);
    let mut queued = vec![false; proc.blocks.len()];
    let mut touched = vec![false; n];
    let mut slots = vec![0usize; slot_table_len(proc)];
    let mut in_slots = vec![0usize; slots.len()];
    let mut call_in = Vec::new();
    while let Some(b) = pending.pop_front() {
        queued[b] = false;
        let block = &proc.blocks[b];
        let mut flow = BlockFlow::new(
            block,
            &mut slots,
            entries[b].as_ref().unwrap().clone(),
            sums,
        );
        for instr in &block.body {
            flow.step(instr, &mut touched, &mut call_in);
        }
        let end_words = flow.words;
        for label in block.tail.labels() {
            let Some(mut words) = BlockFlow::on_exit(&slots, &end_words, &block.tail, *label)
            else {
                continue;
            };
            let next = info.heads[label];
            let target = &proc.blocks[next];
            if let Link::Fork(fork) = &target.head {
                for (s, v) in target.head.values().iter().enumerate() {
                    in_slots[v.0 as usize] = s;
                }
                if !refine_words(&in_slots, &mut words, &fork.cond, fork.labels[0] == *label) {
                    continue;
                }
            }
            let changed = if let Some(entry) = &mut entries[next] {
                entry
                    .iter_mut()
                    .zip(words)
                    .fold(false, |change, (a, b)| a.join(b) || change)
            } else {
                entries[next] = Some(words);
                true
            };
            if changed && !queued[next] {
                queued[next] = true;
                pending.push_back(next);
            }
        }
    }
    entries
}

pub(super) struct IdleSpan {
    pub(super) block: usize,
    pub(super) slot: usize,
    pub(super) first: usize,
    pub(super) last: usize,
    pub(super) steps: usize,
    /// True when an instruction of the block touches the word after the
    /// span; false when the word stays idle to the exit of the block.
    pub(super) reused: bool,
}

pub(super) fn spans(
    proc: &Proc,
    info: &ProcInfo,
    sums: &Sums,
    index: Option<usize>,
    threshold: f64,
) -> Vec<IdleSpan> {
    let mut found = Vec::new();
    let mut slots = vec![0usize; slot_table_len(proc)];
    let mut call_in = Vec::new();
    for (b, (block, entry)) in proc
        .blocks
        .iter()
        .zip(entries(proc, info, sums, index))
        .enumerate()
    {
        let Some(entry) = entry else { continue };
        let mut idle = vec![None; entry.len()];
        let mut touched = vec![false; entry.len()];
        let mut flow = BlockFlow::new(block, &mut slots, entry, sums);
        for (i, instr) in block.body.iter().enumerate() {
            for (start, word) in idle.iter_mut().zip(&flow.words) {
                if word.zero_live() && start.is_none() {
                    *start = Some(i);
                }
            }
            flow.step(instr, &mut touched, &mut call_in);
            for (s, (start, hit)) in idle.iter_mut().zip(&touched).enumerate() {
                if *hit && let Some(first) = start.take() {
                    push(&mut found, b, s, first, i, true, threshold);
                }
            }
        }
        for (s, first) in idle.into_iter().enumerate() {
            if let Some(first) = first {
                push(&mut found, b, s, first, block.body.len(), false, threshold);
            }
        }
    }
    found
}

fn push(
    found: &mut Vec<IdleSpan>,
    block: usize,
    slot: usize,
    first: usize,
    end: usize,
    reused: bool,
    threshold: f64,
) {
    let steps = end - first;
    if steps as f64 > threshold {
        found.push(IdleSpan {
            block,
            slot,
            first,
            last: end - 1,
            steps,
            reused,
        });
    }
}
