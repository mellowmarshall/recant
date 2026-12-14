use recant_mir::ir::{BinOp, Expr, Instr, Link, Proc, Value};
use std::collections::{HashMap, HashSet};

fn excludes(link: &Link, arm: usize, slot: usize, base: u32, size: u32) -> bool {
    let Link::Fork(f) = link else { return false };
    if let Some(n) = recant_mir::eval::eval(&f.cond, &|_| None) {
        return arm != usize::from(n == 0);
    }
    if let Expr::Bin(BinOp::Lt, a, b) = &f.cond
        && let (Expr::Val(v), Expr::Lit(n)) = (&**a, &**b)
    {
        return arm == 0
            && f.values.get(slot) == Some(*v)
            && u64::from(base) + u64::from(*n) <= u64::from(size);
    }
    false
}

fn replaces(i: &Instr, v: Value) -> bool {
    match i {
        Instr::Update { src, .. } | Instr::Mem { src, .. } | Instr::Flag { src, .. } => *src == v,
        Instr::Swap { src, .. } => src.0 == v || src.1 == v,
        Instr::Call { .. } => true,
    }
}

pub(super) fn protects(p: &Proc, sites: &[(usize, usize)], size: u32) -> bool {
    let heads: HashMap<_, _> = p
        .blocks
        .iter()
        .enumerate()
        .flat_map(|(k, b)| {
            b.head
                .labels()
                .iter()
                .enumerate()
                .map(move |(i, l)| (*l, (k, i)))
        })
        .collect();
    let mut todo = Vec::new();
    for &(k, j) in sites {
        let Instr::Mem { addr, .. } = &p.blocks[k].body[j] else {
            return false;
        };
        let (v, base) = match addr {
            Expr::Val(v) => (*v, 0),
            Expr::Bin(BinOp::Add, a, b) => match (&**a, &**b) {
                (Expr::Val(v), Expr::Lit(n)) | (Expr::Lit(n), Expr::Val(v)) => (*v, *n),
                _ => return false,
            },
            _ => return false,
        };
        todo.push((k, j, v, base));
    }
    let mut visited = HashSet::new();
    while let Some((k, start, v, base)) = todo.pop() {
        if !visited.insert((k, start, v, base)) {
            continue;
        }
        let b = &p.blocks[k];
        if b.body[start..].iter().any(|i| replaces(i, v)) || matches!(b.tail, Link::Ends(_)) {
            return false;
        }
        let Some(slot) = b.tail.values().iter().position(|w| w == v) else {
            return false;
        };
        for (i, l) in b.tail.labels().iter().enumerate() {
            let Some(&(j, h)) = heads.get(l) else {
                return false;
            };
            let head = &p.blocks[j].head;
            if !excludes(&b.tail, i, slot, base, size) && !excludes(head, h, slot, base, size) {
                todo.push((j, 0, head.values().at(slot), base));
            }
        }
    }
    true
}
