#![doc = "Runs of zero checks. A local's entry and exit check is an `if` region with empty arms whose condition and assertion are a nonzero literal and `x == 0`, in either order, and `x ^= 0` sets its initial value. A run of them, with nothing else between, is one assertion that the OR of the checked words is zero: it stops exactly when one of the checks stops, since nothing in the run changes the store."]

use crate::shape::Node;
use crate::vars::Vars;
use recant_mir::ir::{BinOp, Expr, Instr, UpdateOp, Value};

const RUN: usize = 4;
const MANY: usize = 256;

fn zero(e: &Expr) -> Option<Value> {
    let x = match e {
        Expr::Not(x) => x,
        Expr::Bin(BinOp::Eq, x, k) if **k == Expr::Lit(0) => x,
        _ => return None,
    };
    match &**x {
        Expr::Val(v) => Some(*v),
        _ => None,
    }
}

enum Part {
    Check(usize),
    Nothing,
}

fn part(n: &Node<'_>, vars: &Vars) -> Result<Option<Part>, String> {
    Ok(match n {
        Node::If {
            cond,
            then,
            els,
            join,
        } if then.is_empty() && els.is_empty() => {
            let word = match (cond, join) {
                (Expr::Lit(k), e) | (e, Expr::Lit(k)) if *k != 0 => zero(e),
                _ => None,
            };
            match word {
                Some(v) => Some(Part::Check(vars.get(v)?)),
                None => None,
            }
        }
        Node::Instr(Instr::Update {
            op: UpdateOp::Xor | UpdateOp::Add | UpdateOp::Sub,
            e: Expr::Lit(0),
            ..
        }) => Some(Part::Nothing),
        _ => None,
    })
}

#[doc = "The run of zero checks at the start of `ns`: its length and the C of its one assertion, when it starts with a check and checks at least `MANY` words. Fewer checks stay one by one, so that the C compiler still knows each word is zero after the entry check."]
pub(crate) fn run(ns: &[Node<'_>], vars: &Vars) -> Result<Option<(usize, String)>, String> {
    let mut words = Vec::new();
    let mut len = 0;
    for n in ns {
        match part(n, vars)? {
            Some(Part::Check(w)) => words.push(w),
            Some(Part::Nothing) if len > 0 => {}
            _ => break,
        }
        len += 1;
    }
    if words.len() < MANY {
        return Ok(None);
    }
    words.sort_unstable();
    words.dedup();
    let mut terms: Vec<String> = Vec::new();
    let mut k = 0;
    while k < words.len() {
        let mut end = k + 1;
        while end < words.len() && words[end] == words[end - 1] + 1 {
            end += 1;
        }
        if end - k >= RUN {
            terms.push(format!("rc_or(v + {}, {})", words[k], end - k));
        } else {
            terms.extend(words[k..end].iter().map(|w| format!("v[{w}]")));
        }
        k = end;
    }
    Ok(Some((len, format!("RC_ASSERT(({}) == 0u);", terms.join(" | ")))))
}
