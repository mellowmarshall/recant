use crate::expr::c;
use crate::footprint::Facts;
use crate::shape::Node;
use crate::vars::Vars;
use recant_mir::ir::{Dir, FlagOp, Instr, MemOp, UpdateOp};

pub(crate) struct Body<'v> {
    vars: &'v Vars,
    facts: &'v Facts,
    deep: bool,
    pub(crate) text: String,
    pub(crate) depth: usize,
    pub(crate) fresh: usize,
}

pub(crate) fn function_name(proc: Option<usize>, dir: Dir) -> String {
    let d = match dir {
        Dir::Forward => 'f',
        Dir::Backward => 'b',
    };
    match proc {
        None => format!("rc_main_{d}"),
        Some(i) => format!("rc_p{i}_{d}"),
    }
}

impl<'v> Body<'v> {
    pub(crate) fn new(vars: &'v Vars, facts: &'v Facts, deep: bool) -> Body<'v> {
        Body {
            vars,
            facts,
            deep,
            text: String::new(),
            depth: 1,
            fresh: 0,
        }
    }

    pub(crate) fn line(&mut self, s: &str) {
        for _ in 0..self.depth {
            self.text.push_str("    ");
        }
        self.text.push_str(s);
        self.text.push('\n');
    }

    fn var(&self, v: recant_mir::ir::Value) -> Result<String, String> {
        Ok(format!("v[{}]", self.vars.get(v)?))
    }

    pub(crate) fn nodes(&mut self, ns: &[Node<'_>]) -> Result<(), String> {
        let pairs = if self.deep {
            Vec::new()
        } else {
            crate::undo::pairs(self.facts, self.vars, ns)?
        };
        let mut start: Vec<Option<&crate::undo::Undo>> = vec![None; ns.len()];
        let mut end = vec![false; ns.len()];
        for u in &pairs {
            start[u.at] = Some(u);
            end[u.end] = true;
        }
        let mut restore: Vec<Option<(String, &crate::undo::Undo)>> =
            (0..ns.len()).map(|_| None).collect();
        let mut fused = 0;
        for (k, n) in ns.iter().enumerate() {
            if fused > 0 {
                fused -= 1;
                continue;
            }
            let mut written: Option<Vec<usize>> = Some(Vec::new());
            let run: Vec<&Instr> = ns[k..]
                .iter()
                .zip(start[k..].iter().zip(&end[k..]))
                .map_while(|(n, (s, e))| {
                    let i = match n {
                        Node::Instr(i @ Instr::Update { .. })
                            if !e
                                && s.is_none_or(|u| {
                                    u.check.is_empty()
                                        && u.mem.is_empty()
                                        && written
                                            .as_ref()
                                            .is_some_and(|w| !u.vars.iter().any(|v| w.contains(v)))
                                }) =>
                        {
                            *i
                        }
                        Node::Instr(i) if !e && s.is_none() => *i,
                        _ => return None,
                    };
                    written = written.take().and_then(|mut w| {
                        w.extend(writes(i, self.vars)?);
                        Some(w)
                    });
                    Some(i)
                })
                .take(5)
                .collect();
            let free = ns[k..]
                .iter()
                .zip(start[k..].iter().zip(&end[k..]))
                .take_while(|(_, (s, e))| s.is_none() && !**e)
                .count();
            if let Some((len, lines)) = crate::zero::run(&ns[k..k + free], self.vars)? {
                for l in &lines {
                    self.line(l);
                }
                fused = len - 1;
                continue;
            }
            if let Some((len, c)) = crate::wide_fuse::fuse(&run, self.vars)? {
                for u in start[k..k + len].iter().flatten() {
                    restore[u.end] = Some((self.snapshot(u), u));
                }
                self.line(&c);
                fused = len - 1;
                continue;
            }
            if let Some((snap, u)) = restore[k].take() {
                self.restore(&snap, u, n)?;
                continue;
            }
            if let Some(u) = start[k] {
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
                let t = format!("rc_t{}", self.fresh);
                self.fresh += 1;
                let words = crate::select::words(self.facts, self.vars, cond, [then, els]);
                let (cond, join) = (c(cond, self.vars)?, c(join, self.vars)?);
                self.line(&format!("{{ const int {t} = {cond} != 0u;"));
                match words {
                    Some(words) => self.select(&t, &words, [then, els])?,
                    None => {
                        self.block(&format!("if ({t}) {{"), then)?;
                        self.block("} else {", els)?;
                        self.line("}");
                    }
                }
                self.line(&format!("RC_ASSERT(({join} != 0u) == {t}); }}"));
                Ok(())
            }
            Node::Loop {
                entry,
                body,
                exit,
                ret,
            } => {
                let range = crate::counted::range(self.facts, self.vars, entry, body, exit, ret);
                let (entry, exit) = (c(entry, self.vars)?, c(exit, self.vars)?);
                self.line(&format!("RC_ASSERT({entry} != 0u);"));
                self.line("for (;;) {");
                self.depth += 1;
                if let Some((x, lo, hi)) = range {
                    self.line(&format!("RC_RANGE(v[{x}], {lo}u, {hi}u);"));
                }
                self.nodes(body)?;
                self.line(&format!("if ({exit} != 0u) break;"));
                self.nodes(ret)?;
                self.line(&format!("RC_ASSERT({entry} == 0u);"));
                self.depth -= 1;
                self.line("}");
                Ok(())
            }
        }
    }

    fn instr(&mut self, i: &Instr) -> Result<(), String> {
        match i {
            Instr::Update { op, src, e, .. } => {
                let (x, e) = (self.var(*src)?, c(e, self.vars)?);
                self.line(&match op {
                    UpdateOp::Add => format!("{x} += {e};"),
                    UpdateOp::Sub => format!("{x} -= {e};"),
                    UpdateOp::Xor => format!("{x} ^= {e};"),
                    UpdateOp::Rotl => format!("{x} = rc_rotl({x}, {e});"),
                    UpdateOp::Rotr => format!("{x} = rc_rotr({x}, {e});"),
                });
            }
            Instr::Swap { src, .. } => {
                let (a, b) = (self.var(src.0)?, self.var(src.1)?);
                self.line(&format!(
                    "{{ const uint32_t rc_w = {a}; {a} = {b}; {b} = rc_w; }}"
                ));
            }
            Instr::Call { dir, proc, .. } => {
                self.line(&format!("{}(v);", function_name(Some(*proc), *dir)));
            }
            Instr::Mem { op, src, addr, .. } => {
                let (x, a) = (self.var(*src)?, c(addr, self.vars)?);
                let effect = match op {
                    MemOp::Exch => {
                        format!("const uint32_t rc_w = rc_m[rc_a]; rc_m[rc_a] = {x}; {x} = rc_w;")
                    }
                    MemOp::Xor => format!("{x} ^= rc_m[rc_a];"),
                };
                self.line(&format!(
                    "{{ const uint32_t rc_a = rc_addr({a}); {effect} }}"
                ));
            }
            Instr::Flag { op, src, .. } => {
                let x = self.var(*src)?;
                match op {
                    FlagOp::Park { z: true } | FlagOp::Wake { z: true } => {
                        self.line(&format!("RC_REQUIRE({x} == 0u, RC_SNULL);"));
                    }
                    FlagOp::Park { z: false } | FlagOp::Wake { z: false } => {}
                    FlagOp::Burn => self.line(&format!("{x} = 0u;")),
                    FlagOp::InExch => {
                        self.line(&format!("RC_REQUIRE({x} == 0u, RC_SNULL);"));
                        self.line(&format!("{x} = rc_in_word();"));
                    }
                    FlagOp::InEnd => self.line(&format!("{x} ^= rc_in_end();")),
                    FlagOp::OutCommit => self.line(&format!("rc_out_word({x});")),
                    FlagOp::Unburn | FlagOp::UnInExch | FlagOp::UnInEnd | FlagOp::UnOutCommit => {
                        self.line("rc_stop(RC_SHORIZON);");
                    }
                }
            }
        }
        Ok(())
    }
}

fn writes(i: &Instr, vars: &Vars) -> Option<Vec<usize>> {
    let vs = match i {
        Instr::Update { src, .. } | Instr::Mem { src, .. } | Instr::Flag { src, .. } => vec![*src],
        Instr::Swap { src, .. } => vec![src.0, src.1],
        _ => return None,
    };
    vs.into_iter().map(|v| vars.get(v).ok()).collect()
}
