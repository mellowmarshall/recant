use recant_mir::ir::{Block, Expr, Fork, Instr, Label, Link, Proc, Region};
use std::collections::HashMap;

#[derive(Debug)]
pub(crate) enum Node<'a> {
    Instr(&'a Instr),
    If {
        cond: &'a Expr,
        then: Vec<Node<'a>>,
        els: Vec<Node<'a>>,
        join: &'a Expr,
    },
    Loop {
        entry: &'a Expr,
        body: Vec<Node<'a>>,
        exit: &'a Expr,
        ret: Vec<Node<'a>>,
    },
}

enum Exit {
    End,
    Join(usize, bool),
    Leave(usize),
    Back(usize),
}

enum Step {
    Block(usize),
    Exit(Exit),
}

struct Shape<'a> {
    p: &'a Proc,
    heads: HashMap<Label, usize>,
    seen: Vec<bool>,
}

pub(crate) fn tree(p: &Proc) -> Result<Vec<Node<'_>>, String> {
    let mut heads = HashMap::new();
    let mut begin = None;
    for (b, block) in p.blocks.iter().enumerate() {
        if matches!(block.head, Link::Ends(_)) && begin.replace(b).is_some() {
            return Err("two blocks begin the procedure".into());
        }
        for l in block.head.labels() {
            if heads.insert(*l, b).is_some() {
                return Err(format!("L{} lands on two blocks", l.0));
            }
        }
    }
    let begin = begin.ok_or("no block begins the procedure")?;
    let mut s = Shape {
        p,
        heads,
        seen: vec![false; p.blocks.len()],
    };
    let mut out = Vec::new();
    match s.run(begin, &mut out)? {
        Exit::End => Ok(out),
        _ => Err("the walk from `begin` does not reach `end`".into()),
    }
}

impl<'a> Shape<'a> {
    fn block(&self, b: usize) -> &'a Block {
        &self.p.blocks[b]
    }

    fn run(&mut self, mut b: usize, out: &mut Vec<Node<'a>>) -> Result<Exit, String> {
        loop {
            if std::mem::replace(&mut self.seen[b], true) {
                return Err(format!("block {b} is reached twice"));
            }
            let block = self.block(b);
            out.extend(block.body.iter().map(Node::Instr));
            let next = match &block.tail {
                Link::Ends(_) => return Ok(Exit::End),
                Link::Jump(l, _) => *l,
                Link::Fork(f) if f.region == Region::Loop => return Ok(Exit::Leave(b)),
                Link::Fork(f) => {
                    let (mut then, mut els) = (Vec::new(), Vec::new());
                    let arms = (
                        self.enter(f.labels[0], &mut then)?,
                        self.enter(f.labels[1], &mut els)?,
                    );
                    let j = match arms {
                        (Exit::Join(j, true), Exit::Join(k, false)) if j == k => j,
                        _ => return Err(format!("the arms of the if at block {b} do not meet")),
                    };
                    let Link::Fork(jf) = &self.block(j).head else {
                        return Err(format!("block {j} is not an if join"));
                    };
                    out.push(Node::If {
                        cond: &f.cond,
                        then,
                        els,
                        join: &jf.cond,
                    });
                    b = j;
                    continue;
                }
            };
            match self.step(next, out)? {
                Step::Block(h) => b = h,
                Step::Exit(e) => return Ok(e),
            }
        }
    }

    fn step(&mut self, mut l: Label, out: &mut Vec<Node<'a>>) -> Result<Step, String> {
        loop {
            let h = *self
                .heads
                .get(&l)
                .ok_or_else(|| format!("L{} lands nowhere", l.0))?;
            match &self.block(h).head {
                Link::Jump(..) => return Ok(Step::Block(h)),
                Link::Fork(f) if f.region == Region::If => {
                    return Ok(Step::Exit(Exit::Join(h, l == f.labels[0])));
                }
                Link::Fork(f) if l == f.labels[0] => l = self.lp(h, f, out)?,
                Link::Fork(_) => return Ok(Step::Exit(Exit::Back(h))),
                Link::Ends(_) => return Err(format!("L{} lands on `begin`", l.0)),
            }
        }
    }

    fn enter(&mut self, l: Label, out: &mut Vec<Node<'a>>) -> Result<Exit, String> {
        match self.step(l, out)? {
            Step::Block(h) => self.run(h, out),
            Step::Exit(e) => Ok(e),
        }
    }

    fn lp(&mut self, top: usize, f: &'a Fork, out: &mut Vec<Node<'a>>) -> Result<Label, String> {
        let mut body = Vec::new();
        let Exit::Leave(x) = self.run(top, &mut body)? else {
            return Err(format!("the loop at block {top} has no exit"));
        };
        let Link::Fork(xf) = &self.block(x).tail else {
            return Err(format!("block {x} is not a loop exit"));
        };
        let mut ret = Vec::new();
        match self.enter(xf.labels[1], &mut ret)? {
            Exit::Back(t) if t == top => {}
            _ => {
                return Err(format!(
                    "the loop at block {top} does not return to its top"
                ));
            }
        }
        out.push(Node::Loop {
            entry: &f.cond,
            body,
            exit: &xf.cond,
            ret,
        });
        Ok(xf.labels[0])
    }
}
