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
    depth: usize,
    fresh: usize,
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

    fn line(&mut self, s: &str) {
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
            self.facts.pairs(self.vars, ns)
        };
        let mut restore: Vec<Option<(String, Vec<usize>)>> = vec![None; ns.len()];
        let mut fused = 0;
        for (k, n) in ns.iter().enumerate() {
            if fused > 0 {
                fused -= 1;
                continue;
            }
            let run: Vec<&Instr> = ns[k..]
                .iter()
                .map_while(|n| match n {
                    Node::Instr(i) => Some(*i),
                    _ => None,
                })
                .take(5)
                .collect();
            if let Some((len, c)) = crate::wide_fuse::fuse(&run, self.vars)? {
                self.line(&c);
                fused = len - 1;
                continue;
            }
            if let Some((snap, vars)) = restore[k].take() {
                for (slot, var) in vars.iter().enumerate() {
                    self.line(&format!("v[{var}] = {snap}[{slot}];"));
                }
                continue;
            }
            if let Some(&(_, j)) = pairs.iter().find(|(i, _)| *i == k)
                && let Node::Instr(Instr::Call { proc, .. }) = n
            {
                let vars: Vec<usize> = self.facts.get(*proc).writes.iter().copied().collect();
                let snap = format!("rc_s{}", self.fresh);
                self.fresh += 1;
                if !vars.is_empty() {
                    self.line(&format!("uint32_t {snap}[{}];", vars.len()));
                    for (slot, var) in vars.iter().enumerate() {
                        self.line(&format!("{snap}[{slot}] = v[{var}];"));
                    }
                }
                restore[j] = Some((snap, vars));
            }
            self.node(n)?;
        }
        Ok(())
    }

    fn block(&mut self, open: &str, ns: &[Node<'_>]) -> Result<(), String> {
        self.line(open);
        self.depth += 1;
        self.nodes(ns)?;
        self.depth -= 1;
        Ok(())
    }

    fn node(&mut self, n: &Node<'_>) -> Result<(), String> {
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
                let (cond, join) = (c(cond, self.vars)?, c(join, self.vars)?);
                self.line(&format!("{{ const int {t} = {cond} != 0u;"));
                self.block(&format!("if ({t}) {{"), then)?;
                self.block("} else {", els)?;
                self.line("}");
                self.line(&format!("RC_ASSERT(({join} != 0u) == {t}); }}"));
                Ok(())
            }
            Node::Loop {
                entry,
                body,
                exit,
                ret,
            } => {
                let (entry, exit) = (c(entry, self.vars)?, c(exit, self.vars)?);
                self.line(&format!("RC_ASSERT({entry} != 0u);"));
                self.block("for (;;) {", body)?;
                self.depth += 1;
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
