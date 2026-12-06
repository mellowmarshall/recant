use recant_mir::ir::{Block, Expr, Instr, Link, Value};
use std::collections::BTreeMap;

pub(super) fn compact(block: &Block) -> (Block, usize) {
    let mut values = Values(BTreeMap::new());
    let block = Block {
        head: values.link(&block.head),
        body: block.body.iter().map(|i| values.instruction(i)).collect(),
        tail: values.link(&block.tail),
    };
    (block, values.0.len().max(1))
}

struct Values(BTreeMap<Value, Value>);

impl Values {
    fn value(&mut self, old: Value) -> Value {
        let next = Value(self.0.len() as u32);
        *self.0.entry(old).or_insert(next)
    }

    fn list(&mut self, values: &[Value]) -> Vec<Value> {
        values.iter().map(|v| self.value(*v)).collect()
    }

    fn pair(&mut self, pair: (Value, Value)) -> (Value, Value) {
        (self.value(pair.0), self.value(pair.1))
    }

    fn expr(&mut self, e: &Expr) -> Expr {
        match e {
            Expr::Lit(v) => Expr::Lit(*v),
            Expr::Val(v) => Expr::Val(self.value(*v)),
            Expr::Bin(op, a, b) => Expr::Bin(*op, Box::new(self.expr(a)), Box::new(self.expr(b))),
            Expr::Not(a) => Expr::Not(Box::new(self.expr(a))),
            Expr::Shift(op, a, n) => Expr::Shift(*op, Box::new(self.expr(a)), *n),
        }
    }

    fn link(&mut self, link: &Link) -> Link {
        match link {
            Link::Ends(v) => Link::Ends(self.list(v)),
            Link::Jump(l, v) => Link::Jump(*l, self.list(v)),
            Link::Fork(f) => {
                let mut f = f.clone();
                f.values = self.list(&f.values);
                f.cond = self.expr(&f.cond);
                Link::Fork(f)
            }
        }
    }

    fn instruction(&mut self, i: &Instr) -> Instr {
        match i {
            Instr::Update { op, dst, src, e } => Instr::Update {
                op: *op,
                dst: self.value(*dst),
                src: self.value(*src),
                e: self.expr(e),
            },
            Instr::Swap { dst, src } => Instr::Swap {
                dst: self.pair(*dst),
                src: self.pair(*src),
            },
            Instr::Call {
                dir,
                proc,
                args,
                results,
            } => Instr::Call {
                dir: *dir,
                proc: *proc,
                args: self.list(args),
                results: self.list(results),
            },
            Instr::Mem { op, dst, src, addr } => Instr::Mem {
                op: *op,
                dst: self.value(*dst),
                src: self.value(*src),
                addr: self.expr(addr),
            },
            Instr::Flag { op, dst, src } => Instr::Flag {
                op: *op,
                dst: self.value(*dst),
                src: self.value(*src),
            },
        }
    }
}
