use recant_mir::eval::{apply, eval};
use recant_mir::ir::{BinOp, Block, Expr, FlagOp, Instr, Label, Link, Proc, Value};
use recant_mir::park::{Flag, Gives, Need, Sums};
use recant_mir::wf::ProcInfo;
use std::collections::{HashMap, VecDeque};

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

struct BlockFlow<'a> {
    slots: HashMap<Value, usize>,
    words: Vec<Word>,
    sums: &'a Sums,
}

impl<'a> BlockFlow<'a> {
    fn new(b: &Block, words: Vec<Word>, sums: &'a Sums) -> Self {
        let slots = b
            .head
            .values()
            .iter()
            .copied()
            .enumerate()
            .map(|(s, v)| (v, s))
            .collect();
        Self { slots, words, sums }
    }

    fn slot(&self, v: Value) -> usize {
        self.slots[&v]
    }

    fn value(&self, e: &Expr) -> Option<u32> {
        eval(e, &|v| self.words[self.slot(v)].value)
    }

    fn refine(&mut self, e: &Expr, truth: bool) -> bool {
        if self.value(e).is_some_and(|v| (v != 0) != truth) {
            return false;
        }
        let known = match e {
            Expr::Val(v) if !truth => Some((*v, 0)),
            Expr::Not(inner) => return self.refine(inner, !truth),
            Expr::Bin(BinOp::Eq, a, b) if truth => match (a.as_ref(), b.as_ref()) {
                (Expr::Val(v), b) => self.value(b).map(|x| (*v, x)).or_else(|| {
                    if let Expr::Val(v) = b {
                        self.value(a).map(|x| (*v, x))
                    } else {
                        None
                    }
                }),
                (a, Expr::Val(v)) => self.value(a).map(|x| (*v, x)),
                _ => None,
            },
            _ => None,
        };
        if let Some((v, x)) = known {
            let slot = self.slot(v);
            self.words[slot].value = Some(x);
        }
        true
    }

    fn step(&mut self, instr: &Instr, touched: &mut [bool]) {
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
                self.slots.insert(*dst, s);
            }
            Instr::Swap { src, dst } => {
                let (a, b) = (self.slot(src.0), self.slot(src.1));
                touched[a] = true;
                touched[b] = true;
                self.words.swap(a, b);
                self.slots.extend([(dst.0, a), (dst.1, b)]);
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
                    FlagOp::InExch | FlagOp::UnInExch => {
                        word.value = None;
                    }
                    _ => {}
                }
                self.slots.insert(*dst, s);
            }
            Instr::Mem { src, dst, addr, .. } => {
                let s = self.slot(*src);
                touched[s] = true;
                addr.each_value(&mut |v| touched[self.slot(v)] = true);
                self.words[s].value = None;
                self.slots.insert(*dst, s);
            }
            Instr::Call {
                dir,
                proc,
                args,
                results,
            } => {
                let summary = self.sums.of(*dir, *proc);
                let input: Vec<_> = args.iter().map(|v| self.words[self.slot(*v)]).collect();
                for (k, (v, r)) in args.iter().zip(results).enumerate() {
                    let s = self.slot(*v);
                    let keeps =
                        summary.needs[k] == Need::Any && summary.gives[k] == Gives::Keeps(k);
                    touched[s] = !keeps;
                    self.words[s] = if keeps {
                        input[k]
                    } else {
                        let park = match summary.gives[k] {
                            Gives::Is(f) => Some(f),
                            Gives::Keeps(j) => input[j].park,
                        };
                        Word {
                            value: (park == Some(Some(true))).then_some(0),
                            park,
                        }
                    };
                    self.slots.insert(*r, s);
                }
            }
        }
    }

    fn on_exit(mut self, tail: &Link, label: Label) -> Option<Vec<Word>> {
        if let Link::Fork(fork) = tail
            && !self.refine(&fork.cond, fork.labels[0] == label)
        {
            return None;
        }
        Some(
            tail.values()
                .iter()
                .map(|v| self.words[self.slot(*v)])
                .collect(),
        )
    }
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
    while let Some(b) = pending.pop_front() {
        queued[b] = false;
        let block = &proc.blocks[b];
        let mut flow = BlockFlow::new(block, entries[b].as_ref().unwrap().clone(), sums);
        for instr in &block.body {
            flow.step(instr, &mut touched);
        }
        for label in block.tail.labels() {
            let Some(words) = (BlockFlow {
                slots: flow.slots.clone(),
                words: flow.words.clone(),
                sums,
            })
            .on_exit(&block.tail, *label) else {
                continue;
            };
            let next = info.heads[label];
            let target = &proc.blocks[next];
            let mut incoming = BlockFlow::new(target, words, sums);
            if let Link::Fork(fork) = &target.head
                && !incoming.refine(&fork.cond, fork.labels[0] == *label)
            {
                continue;
            }
            let changed = if let Some(entry) = &mut entries[next] {
                entry
                    .iter_mut()
                    .zip(incoming.words)
                    .fold(false, |change, (a, b)| a.join(b) || change)
            } else {
                entries[next] = Some(incoming.words);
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
}

pub(super) fn spans(
    proc: &Proc,
    info: &ProcInfo,
    sums: &Sums,
    index: Option<usize>,
    threshold: f64,
) -> Vec<IdleSpan> {
    let mut found = Vec::new();
    for (b, (block, entry)) in proc
        .blocks
        .iter()
        .zip(entries(proc, info, sums, index))
        .enumerate()
    {
        let Some(entry) = entry else { continue };
        let mut idle = vec![None; entry.len()];
        let mut touched = vec![false; entry.len()];
        let mut flow = BlockFlow::new(block, entry, sums);
        for (i, instr) in block.body.iter().enumerate() {
            for (start, word) in idle.iter_mut().zip(&flow.words) {
                if word.zero_live() && start.is_none() {
                    *start = Some(i);
                }
            }
            flow.step(instr, &mut touched);
            for (s, (start, hit)) in idle.iter_mut().zip(&touched).enumerate() {
                if *hit && let Some(first) = start.take() {
                    push(&mut found, b, s, first, i, threshold);
                }
            }
        }
        for (s, first) in idle.into_iter().enumerate() {
            if let Some(first) = first {
                push(&mut found, b, s, first, block.body.len(), threshold);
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
        });
    }
}
