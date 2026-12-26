#![doc = "Single-node and instruction emission for C99 procedure bodies: control-flow regions, assertions, updates, swaps, calls, memory operations, and flags."]

use crate::expr::{c_with, write_c_with};
use crate::memzero::ZeroMem;
use crate::shape::Node;
use crate::stmt::Body;
use recant_mir::ir::{Dir, Expr, FlagOp, Instr, MemOp, UpdateOp};
use std::fmt::{self, Write};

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

impl Body<'_, '_> {
    fn emit_empty_assert(&mut self, cond: &Expr, join: &Expr) -> Result<bool, String> {
        let (expect_nz, e) = match (cond, join) {
            (Expr::Lit(k), e) | (e, Expr::Lit(k)) if *k != 0 => (true, e),
            (Expr::Lit(0), e) | (e, Expr::Lit(0)) => (false, e),
            _ => return Ok(false),
        };
        if let Expr::Lit(k) = e {
            if (*k != 0) == expect_nz {
                return Ok(true);
            }
            self.line("RC_ASSERT(0);");
            return Ok(true);
        }
        let text = c_with(e, self.vars, &self.locals)?;
        if expect_nz {
            self.indent();
            let _ = writeln!(self.text, "RC_ASSERT(({text}) != 0u);");
            self.bounds.record(e, text, self.vars, &self.locals)?;
            if let Some(w) = crate::zero::checked_var(
                &Node::If {
                    cond,
                    then: Vec::new(),
                    els: Vec::new(),
                    join,
                },
                self.vars,
            )? {
                self.zero_vars.insert(w);
            }
        } else {
            self.indent();
            let _ = writeln!(self.text, "RC_ASSERT(({text}) == 0u);");
            if let Expr::Val(v) = e {
                self.zero_vars.insert(self.vars.get(*v)?);
            }
        }
        Ok(true)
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
                if then.is_empty() && els.is_empty() && self.emit_empty_assert(cond, join)? {
                    return Ok(());
                }
                let words = crate::select::words(self.vars, cond, [then, els]);
                self.indent();
                let _ = write!(self.text, "{{ const int rc_t{t} = ");
                write_c_with(self.text, cond, self.vars, &self.locals)?;
                self.text.push_str(" != 0u;\n");
                let saved_bounds = self.bounds.clone();
                let saved_zero_vars = self.zero_vars.clone();
                let saved_zero_mem = self.zero_mem.clone();
                match words {
                    Some(words) => self.select(t, &words, [then, els])?,
                    None => {
                        self.indent();
                        let _ = writeln!(self.text, "if (rc_t{t}) {{");
                        self.depth += 1;
                        self.nodes(then)?;
                        self.depth -= 1;
                        self.bounds = saved_bounds.clone();
                        self.zero_vars = saved_zero_vars.clone();
                        self.zero_mem = saved_zero_mem.clone();
                        self.block("} else {", els)?;
                        self.line("}");
                    }
                }
                self.bounds = saved_bounds;
                self.zero_vars = saved_zero_vars;
                self.zero_mem = saved_zero_mem;
                self.indent();
                self.text.push_str("RC_ASSERT((");
                write_c_with(self.text, join, self.vars, &self.locals)?;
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
                write_c_with(self.text, entry, self.vars, &self.locals)?;
                self.text.push_str(" != 0u);\n");
                self.line("for (;;) {");
                self.depth += 1;
                let saved_bounds = self.bounds.clone();
                let saved_zero_vars = self.zero_vars.clone();
                let saved_zero_mem = self.zero_mem.clone();
                self.bounds.clear_facts();
                self.zero_vars.clear();
                self.zero_mem = ZeroMem::new();
                if let Some((x, lo, hi)) = range {
                    let name = self.locals.var_name(x);
                    self.indent();
                    let _ = writeln!(self.text, "RC_RANGE({name}, {lo}u, {hi}u);");
                    self.bounds.push_range(x, lo, hi);
                }
                self.nodes(body)?;
                self.indent();
                self.text.push_str("if (");
                write_c_with(self.text, exit, self.vars, &self.locals)?;
                self.text.push_str(" != 0u) break;\n");
                self.nodes(ret)?;
                self.indent();
                self.text.push_str("RC_ASSERT(");
                write_c_with(self.text, entry, self.vars, &self.locals)?;
                self.text.push_str(" == 0u);\n");
                if range.is_some() {
                    self.bounds.pop_range();
                }
                self.bounds = saved_bounds;
                self.zero_vars = saved_zero_vars;
                self.zero_mem = saved_zero_mem;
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
                if matches!(e, Expr::Lit(0)) {
                    return Ok(());
                }
                let name = self.locals.var_name(x);
                self.indent();
                match op {
                    UpdateOp::Add => {
                        let _ = write!(self.text, "{name} += ");
                        write_c_with(self.text, e, self.vars, &self.locals)?;
                        self.text.push_str(";\n");
                    }
                    UpdateOp::Sub => {
                        let _ = write!(self.text, "{name} -= ");
                        write_c_with(self.text, e, self.vars, &self.locals)?;
                        self.text.push_str(";\n");
                    }
                    UpdateOp::Xor => {
                        let _ = write!(self.text, "{name} ^= ");
                        write_c_with(self.text, e, self.vars, &self.locals)?;
                        self.text.push_str(";\n");
                    }
                    UpdateOp::Rotl => {
                        let _ = write!(self.text, "{name} = rc_rotl({name}, ");
                        write_c_with(self.text, e, self.vars, &self.locals)?;
                        self.text.push_str(");\n");
                    }
                    UpdateOp::Rotr => {
                        let _ = write!(self.text, "{name} = rc_rotr({name}, ");
                        write_c_with(self.text, e, self.vars, &self.locals)?;
                        self.text.push_str(");\n");
                    }
                }
            }
            Instr::Swap { src, .. } => {
                let a = self.locals.var_name(self.vars.get(src.0)?);
                let b = self.locals.var_name(self.vars.get(src.1)?);
                self.indent();
                let _ = writeln!(
                    self.text,
                    "{{ const uint32_t rc_w = {a}; {a} = {b}; {b} = rc_w; }}"
                );
            }
            Instr::Call { dir, proc, .. } => {
                self.indent();
                let _ = writeln!(self.text, "{}(v);", FnName(Some(*proc), *dir));
            }
            Instr::Mem { op, src, addr, .. } => {
                let x = self.locals.var_name(self.vars.get(*src)?);
                let mem = self.mem_ptr();
                let safe =
                    self.bounds
                        .in_bounds(addr, self.vars, &self.locals, self.facts.msize)?;
                self.indent();
                if safe {
                    self.text.push_str("{ const uint32_t rc_a = ");
                    write_c_with(self.text, addr, self.vars, &self.locals)?;
                } else {
                    self.text.push_str("{ const uint32_t rc_a = rc_addr(");
                    write_c_with(self.text, addr, self.vars, &self.locals)?;
                    self.text.push(')');
                }
                match op {
                    MemOp::Exch => {
                        let out = &mut self.text;
                        let _ = writeln!(
                            out,
                            "; const uint32_t rc_w = {mem}[rc_a]; {mem}[rc_a] = {x}; {x} = rc_w; }}"
                        );
                    }
                    MemOp::Xor => {
                        let _ = writeln!(self.text, "; {x} ^= {mem}[rc_a]; }}");
                    }
                }
            }
            Instr::Flag { op, src, .. } => {
                let x = self.locals.var_name(self.vars.get(*src)?);
                match op {
                    FlagOp::Park { z: true } | FlagOp::Wake { z: true } => {
                        self.indent();
                        let _ = writeln!(self.text, "RC_REQUIRE({x} == 0u, RC_SNULL);");
                    }
                    FlagOp::Park { z: false } | FlagOp::Wake { z: false } => {}
                    FlagOp::Burn => {
                        self.indent();
                        let _ = writeln!(self.text, "{x} = 0u;");
                    }
                    FlagOp::InExch => {
                        self.indent();
                        let _ = writeln!(self.text, "RC_REQUIRE({x} == 0u, RC_SNULL);");
                        self.indent();
                        let _ = writeln!(self.text, "{x} = rc_in_word();");
                    }
                    FlagOp::InEnd => {
                        self.indent();
                        let _ = writeln!(self.text, "{x} ^= rc_in_end();");
                    }
                    FlagOp::OutCommit => {
                        self.indent();
                        let _ = writeln!(self.text, "rc_out_word({x});");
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
