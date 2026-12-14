#![doc = "If-conversion: an `if` with a test that is not a literal, whose arms are at most `MOST` updates that cannot stop, runs both arms and keeps the words of the taken one with a conditional expression, which the C compilers make a conditional move, so a test that the data decides costs no mispredicted branch. A word pair `v[w]`, `v[w + 1]` is kept as one 64-bit word. Arms with a swap stay a branch: the C compiler already makes a conditional swap branch-free."]

use crate::footprint::Facts;
use crate::shape::Node;
use crate::stmt::Body;
use crate::vars::Vars;
use recant_mir::ir::{Expr, Instr};
use std::collections::BTreeSet;

const MOST: usize = 6;

fn plain(n: &Node<'_>) -> bool {
    match n {
        Node::Instr(Instr::Update { e, .. }) => !e.can_assert(),
        _ => false,
    }
}

#[doc = "The variables the arms write, when the `if` is if-converted."]
pub(crate) fn words(
    facts: &Facts,
    vars: &Vars,
    cond: &Expr,
    arms: [&[Node<'_>]; 2],
) -> Option<Vec<usize>> {
    let count = arms[0].len() + arms[1].len();
    let all = arms.iter().flat_map(|a| a.iter());
    if matches!(cond, Expr::Lit(_)) || count == 0 || count > MOST || !all.clone().all(plain) {
        return None;
    }
    let mut out = BTreeSet::new();
    for n in all {
        facts.writes_of(vars, n, &mut out);
    }
    Some(out.into_iter().collect())
}

impl Body<'_> {
    pub(crate) fn select(
        &mut self,
        t: &str,
        words: &[usize],
        arms: [&[Node<'_>]; 2],
    ) -> Result<(), String> {
        let read: Vec<String> = words.iter().map(|w| format!("v[{w}]")).collect();
        let read = format!("[{}] = {{ {} }};", words.len(), read.join(", "));
        self.line(&format!("const uint32_t {t}o{read}"));
        self.block("{", arms[0])?;
        self.line("}");
        self.line("{");
        self.depth += 1;
        self.line(&format!("const uint32_t {t}n{read}"));
        for (k, w) in words.iter().enumerate() {
            self.line(&format!("v[{w}] = {t}o[{k}];"));
        }
        self.nodes(arms[1])?;
        let mut k = 0;
        while k < words.len() {
            let w = words[k];
            if words.get(k + 1) == Some(&(w + 1)) {
                self.line(&format!(
                    "rc_put64(v + {w}, {t} ? rc_get64({t}n + {k}) : rc_get64(v + {w}));"
                ));
                k += 2;
            } else {
                self.line(&format!("v[{w}] = {t} ? {t}n[{k}] : v[{w}];"));
                k += 1;
            }
        }
        self.depth -= 1;
        self.line("}");
        Ok(())
    }
}
