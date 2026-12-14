#![doc = "Data-memory footprints: the words that memory exchanges and reads may touch. An address is a literal, or an index, or a literal base plus an index, that an adjacent bounds assertion `index < len` checks, with only assertions between them: a run that goes on past the assertion touched only `[base, base + len)`. Any other address may be any word."]

use crate::expr::c;
use crate::footprint::Facts;
use crate::shape::Node;
use crate::vars::Vars;
use recant_mir::ir::{BinOp, Expr, Instr, MemOp, Value};

#[doc = "A set of memory words: sorted, disjoint, non-adjacent `[lo, hi)` ranges, or `None` for any word."]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Words(Option<Vec<(u64, u64)>>);

impl Words {
    pub(crate) fn none() -> Words {
        Words(Some(Vec::new()))
    }

    pub(crate) fn ranges(&self) -> Option<&[(u64, u64)]> {
        self.0.as_deref()
    }

    pub(crate) fn count(&self) -> Option<u64> {
        self.ranges()
            .map(|rs| rs.iter().map(|(lo, hi)| hi - lo).sum())
    }

    pub(crate) fn add(&mut self, other: &Words) {
        let (Some(a), Some(b)) = (&mut self.0, &other.0) else {
            self.0 = None;
            return;
        };
        a.extend(b);
        a.sort_unstable();
        let mut out: Vec<(u64, u64)> = Vec::with_capacity(a.len());
        for &(lo, hi) in a.iter() {
            match out.last_mut() {
                Some(last) if lo <= last.1 => last.1 = last.1.max(hi),
                _ => out.push((lo, hi)),
            }
        }
        *a = out;
    }

    pub(crate) fn disjoint(&self, other: &Words) -> bool {
        match (&self.0, &other.0) {
            (Some(a), _) if a.is_empty() => true,
            (_, Some(b)) if b.is_empty() => true,
            (Some(a), Some(b)) => a
                .iter()
                .all(|&(lo, hi)| b.iter().all(|&(l, h)| hi <= l || h <= lo)),
            _ => false,
        }
    }
}

#[doc = "The memory words a node may read and may write; every write is also a read."]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Touch {
    pub(crate) reads: Words,
    pub(crate) writes: Words,
}

impl Touch {
    pub(crate) fn nothing() -> Touch {
        Touch {
            reads: Words::none(),
            writes: Words::none(),
        }
    }

    pub(crate) fn add(&mut self, other: &Touch) {
        self.reads.add(&other.reads);
        self.writes.add(&other.writes);
    }
}

fn check<'n>(n: &'n Node<'_>) -> Option<(&'n Expr, &'n Expr)> {
    match n {
        Node::If {
            cond,
            then,
            els,
            join,
        } if then.is_empty() && els.is_empty() => Some((cond, join)),
        _ => None,
    }
}

fn bound(n: &Node<'_>, idx: &str, vars: &Vars) -> Option<u64> {
    let (cond, join) = check(n)?;
    let test = match (cond, join) {
        (Expr::Lit(k), t) | (t, Expr::Lit(k)) if *k != 0 => t,
        _ => return None,
    };
    match test {
        Expr::Bin(BinOp::Lt, e, len) => match **len {
            Expr::Lit(len) if c(e, vars).ok().as_deref() == Some(idx) => Some(u64::from(len)),
            _ => None,
        },
        _ => None,
    }
}

fn span(ns: &[Node<'_>], k: usize, vars: &Vars, src: Value, addr: &Expr) -> Words {
    if let Expr::Lit(a) = addr {
        let a = u64::from(*a);
        return Words(Some(vec![(a, a + 1)]));
    }
    let mut forms = vec![(0, addr)];
    if let Expr::Bin(BinOp::Add, a, b) = addr {
        match (&**a, &**b) {
            (Expr::Lit(base), i) | (i, Expr::Lit(base)) => forms.push((u64::from(*base), i)),
            _ => {}
        }
    }
    let Ok(own) = vars.get(src) else {
        return Words::default();
    };
    let before = ns[..k].iter().rev().take_while(|n| check(n).is_some());
    let after = ns[k + 1..].iter().take_while(|n| check(n).is_some());
    let near: Vec<&Node<'_>> = before.chain(after).collect();
    for (base, idx) in forms {
        let mut reads_own = false;
        idx.each_value(&mut |v| reads_own |= vars.get(v).is_ok_and(|w| w == own));
        let Ok(text) = c(idx, vars) else {
            continue;
        };
        if reads_own {
            continue;
        }
        let len = near.iter().find_map(|n| bound(n, &text, vars));
        if let Some(len) = len
            && base + len <= 1 << 32
        {
            return Words(Some(if len == 0 {
                Vec::new()
            } else {
                vec![(base, base + len)]
            }));
        }
    }
    Words::default()
}

#[doc = "Add to `out` the memory that node `k` of `ns` may touch; with no `facts`, calls touch nothing."]
pub(crate) fn touch(
    facts: Option<&Facts>,
    vars: &Vars,
    ns: &[Node<'_>],
    k: usize,
    out: &mut Touch,
) {
    let lists: Vec<&[Node<'_>]> = match &ns[k] {
        Node::Instr(Instr::Mem { op, src, addr, .. }) => {
            let w = span(ns, k, vars, *src, addr);
            if *op == MemOp::Exch {
                out.writes.add(&w);
            }
            out.reads.add(&w);
            return;
        }
        Node::Instr(Instr::Call { proc, .. }) => {
            if let Some(f) = facts {
                out.add(&f.get(*proc).mem);
            }
            return;
        }
        Node::Instr(_) => return,
        Node::If { then, els, .. } => vec![then, els],
        Node::Loop { body, ret, .. } => vec![body, ret],
    };
    for l in lists {
        for j in 0..l.len() {
            touch(facts, vars, l, j, out);
        }
    }
}
