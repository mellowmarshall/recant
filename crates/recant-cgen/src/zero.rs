#![doc = "Runs of zero checks. A local's entry and exit check is an `if` region with empty arms whose condition and assertion are a nonzero literal and `x == 0`, in either order, and `x ^= 0` sets its initial value. A run of them, with nothing else between, is one assertion that the OR of the checked words is zero: it stops exactly when one of the checks stops, since nothing in the run changes the store."]

use crate::shape::Node;
use crate::stmt::Body;
use crate::undo::Undo;
use crate::vars::Vars;
use recant_mir::ir::{BinOp, Expr, Instr, UpdateOp, Value};
use std::fmt::Write;

const CHUNK: usize = 64;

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

#[doc = "The run of zero checks at the start of `ns`, when it starts with a check and checks at least two words: its length and its sorted unique words."]
pub(crate) fn run(
    ns: &[Node<'_>],
    start: &[Option<&Undo>],
    end: &[bool],
    vars: &Vars,
) -> Result<Option<(usize, Vec<usize>)>, String> {
    let mut words = Vec::new();
    let mut len = 0;
    for (i, n) in ns.iter().enumerate() {
        if start.get(i).is_some_and(Option::is_some) || end.get(i).copied().unwrap_or(false) {
            break;
        }
        match part(n, vars)? {
            Some(Part::Check(w)) => words.push(w),
            Some(Part::Nothing) if len > 0 => {}
            _ => break,
        }
        len += 1;
    }
    if words.len() < 2 {
        return Ok(None);
    }
    words.sort_unstable();
    words.dedup();
    Ok(Some((len, words)))
}

impl Body<'_, '_> {
    pub(crate) fn zero_checks(&mut self, words: &[usize]) {
        for chunk in words.chunks(CHUNK) {
            self.indent();
            self.text.push_str("RC_ASSERT((");
            for (i, w) in chunk.iter().enumerate() {
                if i > 0 {
                    self.text.push_str(" | ");
                }
                let _ = write!(self.text, "v[{w}]");
            }
            self.text.push_str(") == 0u);\n");
        }
    }
}
