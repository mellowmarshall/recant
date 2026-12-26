#![doc = "If-conversion: an `if` with a test that is not a literal, whose arms are at most `MOST` updates that cannot stop, runs both arms and keeps the words of the taken one with a conditional expression, which the C compilers make a conditional move, so a test that the data decides costs no mispredicted branch. A word pair `v[w]`, `v[w + 1]` is kept as one 64-bit word. Arms with a swap stay a branch: the C compiler already makes a conditional swap branch-free."]

use crate::shape::Node;
use crate::stmt::Body;
use crate::vars::Vars;
use recant_mir::ir::{Expr, Instr};
use std::fmt::Write;

const MOST: usize = 6;

fn plain(n: &Node<'_>) -> bool {
    match n {
        Node::Instr(Instr::Update { e, .. }) => !e.can_assert(),
        _ => false,
    }
}

#[doc = "The variables the arms write, when the `if` is if-converted."]
pub(crate) fn words(vars: &Vars, cond: &Expr, arms: [&[Node<'_>]; 2]) -> Option<Vec<usize>> {
    let count = arms[0].len() + arms[1].len();
    let all = arms.iter().flat_map(|a| a.iter());
    if matches!(cond, Expr::Lit(_)) || count == 0 || count > MOST || !all.clone().all(plain) {
        return None;
    }
    let mut out = Vec::with_capacity(count);
    for n in all {
        if let Node::Instr(Instr::Update { src, .. }) = n
            && let Ok(v) = vars.get(*src)
        {
            out.push(v);
        }
    }
    out.sort_unstable();
    out.dedup();
    Some(out)
}

impl Body<'_, '_> {
    fn write_word_array(&mut self, t: usize, suffix: char, words: &[usize]) {
        self.indent();
        let _ = write!(
            self.text,
            "const uint32_t rc_t{t}{suffix}[{}] = {{ ",
            words.len()
        );
        for (i, w) in words.iter().enumerate() {
            if i > 0 {
                self.text.push_str(", ");
            }
            self.locals.write_var(self.text, *w);
        }
        self.text.push_str(" };\n");
    }

    pub(crate) fn select(
        &mut self,
        t: usize,
        words: &[usize],
        arms: [&[Node<'_>]; 2],
    ) -> Result<(), String> {
        self.write_word_array(t, 'o', words);
        self.block("{", arms[0])?;
        self.line("}");
        self.line("{");
        self.depth += 1;
        self.write_word_array(t, 'n', words);
        for (k, w) in words.iter().enumerate() {
            let name = self.locals.var_name(*w);
            self.indent();
            let _ = writeln!(self.text, "{name} = rc_t{t}o[{k}];");
        }
        self.nodes(arms[1])?;
        let mut k = 0;
        while k < words.len() {
            let w = words[k];
            self.indent();
            if words.get(k + 1) == Some(&(w + 1)) && !self.locals.has(w) && !self.locals.has(w + 1)
            {
                let out = &mut self.text;
                let _ = writeln!(
                    out,
                    "rc_put64(v + {w}, rc_t{t} ? rc_get64(rc_t{t}n + {k}) : rc_get64(v + {w}));"
                );
                k += 2;
            } else {
                let name = self.locals.var_name(w);
                let _ = writeln!(self.text, "{name} = rc_t{t} ? rc_t{t}n[{k}] : {name};");
                k += 1;
            }
        }
        self.depth -= 1;
        self.line("}");
        Ok(())
    }
}
