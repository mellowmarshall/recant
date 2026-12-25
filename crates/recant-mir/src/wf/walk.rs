use super::defined::DefinedSet;
use super::live::LiveTable;
use super::{Landing, Mode, ProcLinks, WfError};
use crate::charge::Pos;
use crate::ir::{Expr, Instr, Link, Module, Proc, Value, Values};

pub(super) struct Walk<'a, M: Mode> {
    width: usize,
    procs: usize,
    is_main: bool,
    p: &'a Proc,
    pub(super) errs: Vec<(Option<usize>, String)>,
    pub(super) defined: DefinedSet,
    pub(super) mode: M,
    live: LiveTable<M::Live>,
    pub(super) block: usize,
}

impl<'a, M: Mode> Walk<'a, M> {
    pub(super) fn new(m: &Module, p: &'a Proc) -> Self {
        Self {
            width: m.vars.len(),
            procs: m.procs.len(),
            is_main: std::ptr::eq(p, &m.main),
            p,
            errs: Vec::new(),
            defined: DefinedSet::default(),
            mode: M::new(p.blocks.len()),
            live: LiveTable::new(),
            block: 0,
        }
    }

    fn err(&mut self, msg: String) {
        self.errs.push((Some(self.block), msg));
    }

    pub(super) fn run(mut self) -> Result<M::Out, Vec<WfError>> {
        let (heads, tails, ends) = self.links();
        for b in 0..self.p.blocks.len() {
            self.block_lin(b);
        }
        if let [Some(begin), Some(end)] = ends {
            let mut rs = Vec::new();
            crate::regions::check(self.p, &heads, begin, &mut rs);
            self.errs.extend(rs.into_iter().map(|(b, m)| (Some(b), m)));
            if self.errs.is_empty() {
                let links = ProcLinks {
                    heads,
                    tails,
                    begin,
                    end,
                };
                return Ok(self.mode.finish(
                    self.p,
                    self.width,
                    self.is_main,
                    links,
                    &self.defined,
                ));
            }
        }
        Err(self.errors())
    }

    pub(super) fn errors(self) -> Vec<WfError> {
        let name = &self.p.name;
        self.errs
            .into_iter()
            .map(|(block, msg)| WfError {
                proc: name.clone(),
                block,
                msg,
            })
            .collect()
    }

    pub(super) fn arity(&mut self, link: &Link) {
        if link.values().len() != self.width {
            self.err(format!(
                "a link passes {} values, not {}",
                link.values().len(),
                self.width
            ));
        }
    }

    fn links(&mut self) -> (Landing, Landing, [Option<usize>; 2]) {
        let (mut heads, mut tails) = (Landing::default(), Landing::default());
        let mut ends = [Vec::new(), Vec::new()];
        for (b, block) in self.p.blocks.iter().enumerate() {
            self.block = b;
            for (side, link, map) in [(0, &block.head, &mut heads), (1, &block.tail, &mut tails)] {
                self.arity(link);
                if let Link::Ends(_) = link {
                    ends[side].push(b);
                }
                for l in link.labels() {
                    if map.insert(*l, b).is_some() {
                        self.err(format!("L{} is used twice on the same side", l.0));
                    }
                }
            }
        }
        for (l, &h) in &heads {
            let Some(&t) = tails.get(l) else {
                self.errs
                    .push((Some(h), format!("nothing jumps to L{}", l.0)));
                continue;
            };
            let forks = [&self.p.blocks[t].tail, &self.p.blocks[h].head];
            if forks.iter().all(|k| matches!(k, Link::Fork(_))) {
                self.errs
                    .push((Some(h), format!("L{} links a fork to a fork", l.0)));
            }
        }
        for (l, &t) in &tails {
            if !heads.contains_key(l) {
                self.errs.push((Some(t), format!("L{} lands nowhere", l.0)));
            }
        }
        let one = |v: &Vec<usize>| (v.len() == 1).then(|| v[0]);
        let found = [one(&ends[0]), one(&ends[1])];
        for (side, word) in [(0, "begin"), (1, "end")] {
            if found[side].is_none() {
                self.errs.push((
                    None,
                    format!("{} `{word}` links, not one", ends[side].len()),
                ));
            }
        }
        (heads, tails, found)
    }

    #[inline]
    fn define(&mut self, v: Value, at: Pos) {
        if !self.defined.insert(v) {
            self.err(format!("%{} is defined twice", v.0));
        }
        self.live.insert(v, M::live_pos(at));
    }

    fn define_values(&mut self, vs: &Values, at: Pos) {
        let live_pos = M::live_pos(at);
        for (first, len) in vs.spans() {
            if len > 1 && self.defined.insert_range(first, len) {
                if !self.live.insert_fresh_span(first, len, live_pos) {
                    for i in 0..len as u32 {
                        self.live.insert(Value(first.0.wrapping_add(i)), live_pos);
                    }
                }
                continue;
            }
            for i in 0..len as u32 {
                self.define(Value(first.0.wrapping_add(i)), at);
            }
        }
    }

    #[inline]
    fn consume(&mut self, v: Value, at: Pos) {
        match self.live.remove(v) {
            Some(def) => self.mode.record(self.block, v, def, at),
            None => self.err(format!("%{} is consumed but not live", v.0)),
        }
    }

    fn consume_values(&mut self, vs: &Values, at: Pos) {
        let block = self.block;
        for (first, len) in vs.spans() {
            if len > 1 {
                let mode = &mut self.mode;
                let errs = &mut self.errs;
                if self.live.consume_span(
                    first,
                    len,
                    |v, n, def| mode.record_run(block, v, n, def, at),
                    |v| errs.push((Some(block), format!("%{} is consumed but not live", v.0))),
                ) {
                    continue;
                }
            }
            for i in 0..len as u32 {
                self.consume(Value(first.0.wrapping_add(i)), at);
            }
        }
    }

    fn read(&mut self, e: &Expr, not: Option<Value>) {
        let live = &self.live;
        check_read(&mut self.errs, self.block, e, not, |v| live.contains(v));
    }

    pub(super) fn block_lin(&mut self, b: usize) {
        self.block = b;
        let block = &self.p.blocks[b];
        if block.body.is_empty()
            && block.head.values() == block.tail.values()
            && let Some((first, len)) = single_span(block.head.values())
            && self.defined.insert_range(first, len)
        {
            let in_range = |v: Value| (v.0.wrapping_sub(first.0) as usize) < len;
            if let Link::Fork(f) = &block.head {
                check_read(&mut self.errs, b, &f.cond, None, in_range);
            }
            if let Link::Fork(f) = &block.tail {
                check_read(&mut self.errs, b, &f.cond, None, in_range);
            }
            self.mode
                .record_run(b, first, len, M::live_pos(Pos::Head), Pos::Tail);
            self.mode.seal(b);
            return;
        }
        self.live.prepare_block(block, self.width);
        self.define_values(block.head.values(), Pos::Head);
        if let Link::Fork(f) = &block.head {
            self.read(&f.cond, None);
        }
        for (k, ins) in block.body.iter().enumerate() {
            let at = Pos::Instr(k);
            match ins {
                Instr::Update { dst, src, e, .. } => {
                    self.read(e, Some(*src));
                    self.consume(*src, at);
                    self.define(*dst, at);
                }
                Instr::Swap { dst, src } => {
                    for v in [src.0, src.1] {
                        self.consume(v, at);
                    }
                    for v in [dst.0, dst.1] {
                        self.define(v, at);
                    }
                }
                Instr::Mem { dst, src, addr, .. } => {
                    self.read(addr, Some(*src));
                    self.consume(*src, at);
                    self.define(*dst, at);
                }
                Instr::Flag { dst, src, .. } => {
                    self.consume(*src, at);
                    self.define(*dst, at);
                }
                Instr::Call {
                    proc,
                    args,
                    results,
                    ..
                } => {
                    if *proc >= self.procs {
                        self.err(format!(
                            "a call of procedure {proc}, which is not in the table"
                        ));
                    }
                    if args.len() != self.width || results.len() != self.width {
                        self.err(format!("a call does not pass {} values", self.width));
                    }
                    self.consume_values(args, at);
                    self.live.reanchor_if_empty(results);
                    self.define_values(results, at);
                }
            }
        }
        if let Link::Fork(f) = &block.tail {
            self.read(&f.cond, None);
        }
        self.consume_values(block.tail.values(), Pos::Tail);
        self.mode.seal(b);
        if !self.live.is_empty() {
            let mut left = Vec::new();
            self.live.drain_remaining_ids(&mut left);
            left.sort_unstable();
            for v in left {
                self.err(format!("%{v} is never consumed"));
            }
        }
    }
}

fn single_span(vs: &Values) -> Option<(Value, usize)> {
    let mut spans = vs.spans();
    let first = spans.next()?;
    spans.next().is_none().then_some(first)
}

fn check_read(
    errs: &mut Vec<(Option<usize>, String)>,
    block: usize,
    e: &Expr,
    not: Option<Value>,
    is_live: impl Fn(Value) -> bool,
) {
    e.each_value(&mut |v| {
        if !is_live(v) || Some(v) == not {
            let msg = format!(
                "%{} is read but not live, or is the update's own source",
                v.0
            );
            errs.push((Some(block), msg));
        }
    });
}
