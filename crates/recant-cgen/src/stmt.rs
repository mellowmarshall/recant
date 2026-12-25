use crate::expr::write_c;
use crate::footprint::Facts;
use crate::shape::Node;
use crate::undo::Undo;
use crate::vars::Vars;
use recant_mir::ir::{Dir, FlagOp, Instr, MemOp, UpdateOp};
use std::fmt::{self, Write};

const INDENT: &str = "                                                                ";

pub(crate) struct FnName(pub(crate) Option<usize>, pub(crate) Dir);

impl fmt::Display for FnName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let d = match self.1 {
            Dir::Forward => 'f',
            Dir::Backward => 'b',
        };
        match self.0 {
            None => write!(f, "rc_main_{d}"),
            Some(i) => write!(f, "rc_p{i}_{d}"),
        }
    }
}

fn empty_if(n: &Node<'_>) -> bool {
    let Node::If { then, els, .. } = n else {
        return false;
    };
    then.is_empty() && els.is_empty()
}

pub(crate) struct Body<'v, 'a> {
    vars: &'v Vars,
    facts: &'v Facts,
    deep: bool,
    pub(crate) text: &'a mut String,
    pub(crate) depth: usize,
    pub(crate) fresh: usize,
}

impl<'v, 'a> Body<'v, 'a> {
    pub(crate) fn new(
        vars: &'v Vars,
        facts: &'v Facts,
        deep: bool,
        text: &'a mut String,
    ) -> Body<'v, 'a> {
        Body {
            vars,
            facts,
            deep,
            text,
            depth: 1,
            fresh: 0,
        }
    }

    pub(crate) fn indent(&mut self) {
        let mut spaces = self.depth * 4;
        while spaces > INDENT.len() {
            self.text.push_str(INDENT);
            spaces -= INDENT.len();
        }
        self.text.push_str(&INDENT[..spaces]);
    }

    pub(crate) fn line(&mut self, s: &str) {
        self.indent();
        self.text.push_str(s);
        self.text.push('\n');
    }

    fn fuse_run<'n>(
        &self,
        ns: &[Node<'n>],
        start: &[Option<&Undo>],
        end: &[bool],
        k: usize,
        first: &'n Instr,
    ) -> ([&'n Instr; 5], usize) {
        let mut run = [first; 5];
        let mut run_len = 0;
        let mut written = [0usize; 5];
        let mut written_len = 0;
        let mut written_ok = true;
        for offset in 0..5.min(ns.len() - k) {
            let idx = k + offset;
            if end.get(idx).copied().unwrap_or(false) {
                break;
            }
            let Node::Instr(instr) = &ns[idx] else {
                break;
            };
            let instr = *instr;
            let Instr::Update { src, e, .. } = instr else {
                break;
            };
            if e.can_assert() {
                break;
            }
            if let Some(u) = start.get(idx).copied().flatten() {
                let ok = u.check.is_empty()
                    && u.mem.is_empty()
                    && written_ok
                    && !u.vars.iter().any(|v| written[..written_len].contains(v));
                if !ok {
                    break;
                }
            }
            run[run_len] = instr;
            run_len += 1;
            if written_ok {
                match self.vars.get(*src) {
                    Ok(v) => {
                        written[written_len] = v;
                        written_len += 1;
                    }
                    Err(_) => written_ok = false,
                }
            }
        }
        (run, run_len)
    }

    pub(crate) fn nodes(&mut self, ns: &[Node<'_>]) -> Result<(), String> {
        let pairs = if self.deep {
            Vec::new()
        } else {
            crate::undo::pairs(self.facts, self.vars, ns)?
        };
        let (start, end, mut restore) = if pairs.is_empty() {
            (Vec::new(), Vec::new(), Vec::new())
        } else {
            let mut start: Vec<Option<&Undo>> = vec![None; ns.len()];
            let mut end = vec![false; ns.len()];
            for u in &pairs {
                start[u.at] = Some(u);
                end[u.end] = true;
            }
            let restore: Vec<Option<(usize, &Undo)>> = vec![None; ns.len()];
            (start, end, restore)
        };
        let mut fused = 0;
        for (k, n) in ns.iter().enumerate() {
            if fused > 0 {
                fused -= 1;
                continue;
            }
            let at_start = start.get(k).copied().flatten();
            let at_end = end.get(k).copied().unwrap_or(false);
            if at_start.is_none() && !at_end && empty_if(n) {
                let s_tail = start.get(k..).unwrap_or(&[]);
                let e_tail = end.get(k..).unwrap_or(&[]);
                let zero = crate::zero::run(&ns[k..], s_tail, e_tail, self.vars)?;
                if let Some((len, words)) = zero {
                    self.zero_checks(&words);
                    fused = len - 1;
                    continue;
                }
            }
            if !at_end
                && let Node::Instr(first) = n
                && let Instr::Update { e, .. } = *first
                && !e.can_assert()
            {
                let (run, run_len) = self.fuse_run(ns, &start, &end, k, first);
                if run_len >= 2
                    && let Some((len, c)) = crate::wide_fuse::fuse(&run[..run_len], self.vars)?
                {
                    if !start.is_empty() {
                        for &u in start[k..k + len].iter().flatten() {
                            restore[u.end] = Some((self.snapshot(u), u));
                        }
                    }
                    self.line(&c);
                    fused = len - 1;
                    continue;
                }
            }
            if let Some((snap, u)) = restore.get_mut(k).and_then(Option::take) {
                self.restore(snap, u, n)?;
                continue;
            }
            if let Some(u) = at_start {
                restore[u.end] = Some((self.save(u, n)?, u));
                continue;
            }
            self.node(n)?;
        }
        Ok(())
    }

    pub(crate) fn block(&mut self, open: &str, ns: &[Node<'_>]) -> Result<(), String> {
        self.line(open);
        self.depth += 1;
        self.nodes(ns)?;
        self.depth -= 1;
        Ok(())
    }

    pub(crate) fn node(&mut self, n: &Node<'_>) -> Result<(), String> {
        match n {
            Node::Instr(i) => self.instr(i),
            Node::If {
                cond,
                then,
                els,
                join,
            } => {
                let t = self.fresh;
                self.fresh += 1;
                let words = crate::select::words(self.vars, cond, [then, els]);
                self.indent();
                let _ = write!(self.text, "{{ const int rc_t{t} = ");
                write_c(self.text, cond, self.vars)?;
                self.text.push_str(" != 0u;\n");
                match words {
                    Some(words) => self.select(t, &words, [then, els])?,
                    None => {
                        self.indent();
                        let _ = writeln!(self.text, "if (rc_t{t}) {{");
                        self.depth += 1;
                        self.nodes(then)?;
                        self.depth -= 1;
                        self.block("} else {", els)?;
                        self.line("}");
                    }
                }
                self.indent();
                self.text.push_str("RC_ASSERT((");
                write_c(self.text, join, self.vars)?;
                let _ = writeln!(self.text, " != 0u) == rc_t{t}); }}");
                Ok(())
            }
            Node::Loop {
                entry,
                body,
                exit,
                ret,
            } => {
                let range = crate::counted::range(self.facts, self.vars, entry, body, exit, ret);
                self.indent();
                self.text.push_str("RC_ASSERT(");
                write_c(self.text, entry, self.vars)?;
                self.text.push_str(" != 0u);\n");
                self.line("for (;;) {");
                self.depth += 1;
                if let Some((x, lo, hi)) = range {
                    self.indent();
                    let _ = writeln!(self.text, "RC_RANGE(v[{x}], {lo}u, {hi}u);");
                }
                self.nodes(body)?;
                self.indent();
                self.text.push_str("if (");
                write_c(self.text, exit, self.vars)?;
                self.text.push_str(" != 0u) break;\n");
                self.nodes(ret)?;
                self.indent();
                self.text.push_str("RC_ASSERT(");
                write_c(self.text, entry, self.vars)?;
                self.text.push_str(" == 0u);\n");
                self.depth -= 1;
                self.line("}");
                Ok(())
            }
        }
    }

    fn instr(&mut self, i: &Instr) -> Result<(), String> {
        match i {
            Instr::Update { op, src, e, .. } => {
                let x = self.vars.get(*src)?;
                self.indent();
                match op {
                    UpdateOp::Add => {
                        let _ = write!(self.text, "v[{x}] += ");
                        write_c(self.text, e, self.vars)?;
                        self.text.push_str(";\n");
                    }
                    UpdateOp::Sub => {
                        let _ = write!(self.text, "v[{x}] -= ");
                        write_c(self.text, e, self.vars)?;
                        self.text.push_str(";\n");
                    }
                    UpdateOp::Xor => {
                        let _ = write!(self.text, "v[{x}] ^= ");
                        write_c(self.text, e, self.vars)?;
                        self.text.push_str(";\n");
                    }
                    UpdateOp::Rotl => {
                        let _ = write!(self.text, "v[{x}] = rc_rotl(v[{x}], ");
                        write_c(self.text, e, self.vars)?;
                        self.text.push_str(");\n");
                    }
                    UpdateOp::Rotr => {
                        let _ = write!(self.text, "v[{x}] = rc_rotr(v[{x}], ");
                        write_c(self.text, e, self.vars)?;
                        self.text.push_str(");\n");
                    }
                }
            }
            Instr::Swap { src, .. } => {
                let (a, b) = (self.vars.get(src.0)?, self.vars.get(src.1)?);
                self.indent();
                let _ = writeln!(
                    self.text,
                    "{{ const uint32_t rc_w = v[{a}]; v[{a}] = v[{b}]; v[{b}] = rc_w; }}"
                );
            }
            Instr::Call { dir, proc, .. } => {
                self.indent();
                let _ = writeln!(self.text, "{}(v);", FnName(Some(*proc), *dir));
            }
            Instr::Mem { op, src, addr, .. } => {
                let x = self.vars.get(*src)?;
                self.indent();
                self.text.push_str("{ const uint32_t rc_a = rc_addr(");
                write_c(self.text, addr, self.vars)?;
                match op {
                    MemOp::Exch => {
                        let out = &mut self.text;
                        out.push_str("); const uint32_t rc_w = rc_m[rc_a]; ");
                        let _ = writeln!(out, "rc_m[rc_a] = v[{x}]; v[{x}] = rc_w; }}");
                    }
                    MemOp::Xor => {
                        let _ = writeln!(self.text, "); v[{x}] ^= rc_m[rc_a]; }}");
                    }
                }
            }
            Instr::Flag { op, src, .. } => {
                let x = self.vars.get(*src)?;
                match op {
                    FlagOp::Park { z: true } | FlagOp::Wake { z: true } => {
                        self.indent();
                        let _ = writeln!(self.text, "RC_REQUIRE(v[{x}] == 0u, RC_SNULL);");
                    }
                    FlagOp::Park { z: false } | FlagOp::Wake { z: false } => {}
                    FlagOp::Burn => {
                        self.indent();
                        let _ = writeln!(self.text, "v[{x}] = 0u;");
                    }
                    FlagOp::InExch => {
                        self.indent();
                        let _ = writeln!(self.text, "RC_REQUIRE(v[{x}] == 0u, RC_SNULL);");
                        self.indent();
                        let _ = writeln!(self.text, "v[{x}] = rc_in_word();");
                    }
                    FlagOp::InEnd => {
                        self.indent();
                        let _ = writeln!(self.text, "v[{x}] ^= rc_in_end();");
                    }
                    FlagOp::OutCommit => {
                        self.indent();
                        let _ = writeln!(self.text, "rc_out_word(v[{x}]);");
                    }
                    FlagOp::Unburn | FlagOp::UnInExch | FlagOp::UnInEnd | FlagOp::UnOutCommit => {
                        self.line("rc_stop(RC_SHORIZON);");
                    }
                }
            }
        }
        Ok(())
    }
}
