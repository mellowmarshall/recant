//! The walk of a store loop (`crate::store_loop`): the history region's
//! fill at `C`'s start, and the loop `from k == 0 do k += 1; B; c ^= v;
//! inv(B); c <=> m[s + i]; c <=> m[h + i]; x += 1 loop skip until x_n == L`.

use crate::error::Error;
use crate::ops;
use crate::relation::Top;
use crate::walk::{Role, Walk, stmt, update};
use recant_ast::ast::{BinOp, Expr, MemOp, Name, Stmt, StmtKind, UpdateOp};
use recant_ast::span::Span;
use std::collections::HashSet;

fn exch(x: &str, e: Expr) -> Stmt {
    stmt(StmtKind::Mem {
        op: MemOp::Exch,
        x: Name {
            text: x.to_string(),
            span: Span::default(),
        },
        e,
    })
}

impl Walk<'_> {
    /// `C`'s first statements after the shadows' fill: a fresh ancilla's
    /// 0 into each word of each history region, in array order.
    pub(crate) fn history_fill(&mut self) -> Vec<Stmt> {
        let Some(m) = self.f.memory.as_ref() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for a in &m.arrays {
            let Some(h) = a.history else { continue };
            for i in 0..a.len() {
                let z = self.aux_for(&format!("zero.{}.{i}", a.param), Role::History);
                self.path.lost(&z);
                out.push(exch(&z, ops::lit(h + i)));
            }
        }
        out
    }

    /// The loop of store loop `h` (module documentation of
    /// `crate::store_loop`), then the copies of its exit edge; the block
    /// it exits to.
    pub(crate) fn lift_store_loop(&mut self, h: usize) -> Result<(Vec<Stmt>, usize), Error> {
        let f = self.f;
        let sl =
            self.store_loops.get(&h).cloned().ok_or_else(|| {
                Error::Internal(format!("no store loop at `%{}`", f.blocks[h].label))
            })?;
        let m = f
            .memory
            .as_ref()
            .ok_or_else(|| Error::Internal("a store loop with no memory".into()))?;
        let label = f.blocks[h].label.clone();
        let k = self.aux_for(&format!("k.{label}.{}", self.tops.len()), Role::Counter);
        let mut carried = Vec::new();
        for c in &sl.counters {
            let x = self.var_of.get(&c.phi).cloned().ok_or_else(|| {
                Error::Internal(format!("the counter `%{}` has no ancilla", c.phi))
            })?;
            self.mutable.insert(x.clone());
            carried.push(x);
        }
        self.tops.push(Top {
            block: label.clone(),
            iteration: None,
            counter: k.clone(),
            left: None,
            path: self.path.clone(),
        });
        let before = self.path.clone();
        self.path.lost(&k);
        let known: HashSet<String> = self.env.keys().cloned().collect();
        self.pass = Some(h);
        self.held = sl.stores.iter().map(|s| s.name.clone()).collect();
        let mut pass = self.region(h, Some(sl.latch))?;
        self.steps(sl.latch, &mut pass)?;
        self.pass = None;
        self.held.clear();
        let mut body = vec![update(UpdateOp::Add, &k, ops::lit(1))];
        body.extend(pass.iter().cloned());
        let mut carriers = Vec::new();
        for s in &sl.stores {
            let c = self.aux_for(&format!("carry.{}", s.name), Role::Carrier);
            let v = self.read(&s.value, None)?.e;
            body.push(self.at.place(update(UpdateOp::Xor, &c, v), s.line));
            carriers.push(c);
        }
        body.extend(crate::embed::invert(&pass).map_err(Error::Internal)?);
        for (s, c) in sl.stores.iter().zip(&carriers) {
            let a = &m.arrays[s.array];
            let x = match s.plus {
                0 => ops::var(&carried[s.counter]),
                n => ops::bin(BinOp::Add, ops::var(&carried[s.counter]), ops::lit(n)),
            };
            let x = match s.scale {
                1 => x,
                2 => ops::bin(BinOp::Shl, x, ops::lit(1)),
                _ => return Err(Error::Internal(format!("bad store scale {}", s.scale))),
            };
            let len = a.len() - s.k;
            let hist = a
                .history
                .ok_or_else(|| Error::Internal(format!("`%{}` has no history region", a.param)))?;
            for base in [m.reached(s.array), hist] {
                let at = crate::store::bounded_address(base + s.k, len, x.clone());
                body.push(self.at.place(exch(c, at), s.line));
            }
        }
        for (c, x) in sl.counters.iter().zip(&carried) {
            body.push(self.at.place(update(UpdateOp::Add, x, ops::lit(1)), c.line));
        }
        let limit = self.read(&sl.limit, None)?.e;
        let until = ops::bin(BinOp::Eq, ops::var(&carried[sl.test]), limit);
        let first = f.blocks[h]
            .phis
            .first()
            .map_or(f.blocks[h].term_line, |p| p.line);
        let lp = stmt(StmtKind::Loop {
            a: ops::bin(BinOp::Eq, ops::var(&k), ops::lit(0)),
            b: body,
            r: Vec::new(),
            c: until,
        });
        let mut out = vec![self.at.place(lp, first)];
        self.path = before;
        for x in carried.iter().chain([&k]) {
            self.path.lost(x);
        }
        self.env.retain(|n, _| known.contains(n));
        out.extend(self.copies(sl.latch, sl.exit)?);
        Ok((out, sl.exit))
    }
}
