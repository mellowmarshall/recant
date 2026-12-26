#![doc = "Code emission for undo pairs: saving and restoring variables and memory ranges, including 64-bit fused saves and `memset` restores for large provably-zero variable and memory ranges."]

use crate::memzero::MIN_MEM_ZERO;
use crate::shape::Node;
use crate::stmt::Body;
use crate::undo::{MOST, Undo};
use crate::zero::MIN_ZERO_LOOP;
use std::fmt::Write;

pub(crate) struct Saved {
    pub(crate) id: usize,
    pub(crate) opt: bool,
    pub(crate) zero_mem: bool,
    pub(crate) live_vars: Vec<usize>,
    pub(crate) zero_var_runs: Vec<(usize, usize)>,
}

fn for_runs(vars: &[usize], mut f: impl FnMut(usize, usize, usize)) {
    let mut iter = vars.iter().enumerate();
    let Some((mut at, &first)) = iter.next() else {
        return;
    };
    let (mut lo, mut len) = (first, 1);
    for (slot, &var) in iter {
        if lo + len == var {
            len += 1;
        } else {
            f(at, lo, len);
            (at, lo, len) = (slot, var, 1);
        }
    }
    f(at, lo, len);
}

fn split_bulk_vars(
    vars: &[usize],
    is_zero: impl Fn(usize) -> bool,
) -> (Vec<usize>, Vec<(usize, usize)>) {
    let mut live = Vec::new();
    let mut zero_runs = Vec::new();
    let mut i = 0;
    while i < vars.len() {
        let w = vars[i];
        if is_zero(w) {
            let mut end = i + 1;
            while end < vars.len() && vars[end] == vars[end - 1] + 1 && is_zero(vars[end]) {
                end += 1;
            }
            let len = end - i;
            if len >= MIN_ZERO_LOOP {
                zero_runs.push((w, len));
                i = end;
                continue;
            }
            live.extend_from_slice(&vars[i..end]);
            i = end;
        } else {
            live.push(w);
            i += 1;
        }
    }
    (live, zero_runs)
}

impl Body<'_, '_> {
    fn write_saved(&mut self, snap: usize, suffix: &str, vars: &[usize]) {
        self.indent();
        let _ = write!(
            self.text,
            "const uint32_t rc_s{snap}{suffix}[{}] = {{ ",
            vars.len()
        );
        for (i, v) in vars.iter().enumerate() {
            if i > 0 {
                self.text.push_str(", ");
            }
            self.locals.write_var(self.text, *v);
        }
        self.text.push_str(" };\n");
    }

    pub(crate) fn save(&mut self, u: &Undo, n: &Node<'_>) -> Result<Saved, String> {
        let saved = self.snapshot(u);
        self.node(n)?;
        if !u.check.is_empty() {
            self.write_saved(saved.id, "c", &u.check);
        }
        Ok(saved)
    }

    pub(crate) fn snapshot(&mut self, u: &Undo) -> Saved {
        if u.opt_id {
            let id = self.fresh_opt;
            self.fresh_opt += 1;
            if u.vars.len() == 2 && u.vars[1] == u.vars[0] + 1 {
                let load = self.locals.load64([u.vars[0], u.vars[1]]);
                self.indent();
                let _ = writeln!(self.text, "const uint64_t rc_o{id} = {load};");
            } else if let [var] = u.vars.as_slice() {
                let name = self.locals.var_name(*var);
                self.indent();
                let _ = writeln!(self.text, "const uint32_t rc_o{id} = {name};");
            }
            return Saved {
                id,
                opt: true,
                zero_mem: false,
                live_vars: Vec::new(),
                zero_var_runs: Vec::new(),
            };
        }
        let snap = self.fresh;
        self.fresh += 1;
        let (live_vars, zero_var_runs) = if u.vars.len() > MOST {
            let (live, zeros) = split_bulk_vars(&u.vars, |w| {
                !self.locals.has(w) && self.zero_vars.contains(&w)
            });
            if !live.is_empty() {
                let len = live.len();
                self.indent();
                let _ = writeln!(self.text, "static uint32_t rc_s{snap}[{len}];");
                for_runs(&live, |at, lo, run_len| {
                    self.indent();
                    let _ = writeln!(
                        self.text,
                        "memcpy(rc_s{snap} + {at}, v + {lo}, (size_t){run_len} * sizeof *v);"
                    );
                });
            }
            (live, zeros)
        } else {
            if !u.vars.is_empty() {
                self.write_saved(snap, "", &u.vars);
            }
            (Vec::new(), Vec::new())
        };
        let total: u64 = u.mem.iter().map(|(lo, hi)| hi - lo).sum();
        let zero_mem = total >= MIN_MEM_ZERO && self.zero_mem.covers_guaranteed(&u.mem);
        if total > 0 && !zero_mem {
            self.indent();
            let out = &mut self.text;
            let _ = writeln!(out, "static uint32_t rc_s{snap}m[{total}];");
            let mut at = 0;
            for (lo, hi) in &u.mem {
                self.indent();
                let _ = writeln!(
                    self.text,
                    "memcpy(rc_s{snap}m + {at}, rc_m + {lo}, (size_t){} * sizeof *rc_m);",
                    hi - lo
                );
                at += hi - lo;
            }
        }
        Saved {
            id: snap,
            opt: false,
            zero_mem,
            live_vars,
            zero_var_runs,
        }
    }

    pub(crate) fn restore(
        &mut self,
        saved: &Saved,
        u: &Undo,
        n: &Node<'_>,
    ) -> Result<Option<usize>, String> {
        if saved.opt {
            if u.vars.len() == 2 && u.vars[1] == u.vars[0] + 1 {
                let put = self
                    .locals
                    .store64([u.vars[0], u.vars[1]], &format!("rc_o{}", saved.id));
                self.line(&put);
            } else if let [var] = u.vars.as_slice() {
                let name = self.locals.var_name(*var);
                self.indent();
                let _ = writeln!(self.text, "{name} = rc_o{};", saved.id);
            }
            return Ok(None);
        }
        let snap = saved.id;
        let checked = !u.check.is_empty();
        let guard = if checked && saved.zero_mem {
            let g = self.fresh_opt;
            self.fresh_opt += 1;
            self.indent();
            let _ = writeln!(self.text, "RC_UNUSED int rc_mz{g} = 0;");
            Some(g)
        } else {
            None
        };
        if checked {
            self.indent();
            self.text.push_str("if (");
            for (k, v) in u.check.iter().enumerate() {
                if k > 0 {
                    self.text.push_str(" && ");
                }
                self.locals.write_var(self.text, *v);
                let _ = write!(self.text, " == rc_s{snap}c[{k}]");
            }
            self.text.push_str(") {\n");
            self.depth += 1;
        }
        if u.vars.len() > MOST {
            if !saved.live_vars.is_empty() {
                for_runs(&saved.live_vars, |at, lo, run_len| {
                    self.indent();
                    let _ = writeln!(
                        self.text,
                        "memcpy(v + {lo}, rc_s{snap} + {at}, (size_t){run_len} * sizeof *v);"
                    );
                });
            }
            for &(lo, len) in &saved.zero_var_runs {
                self.indent();
                let _ = writeln!(self.text, "memset(v + {lo}, 0, (size_t){len} * sizeof *v);");
            }
        } else {
            for (slot, var) in u.vars.iter().enumerate() {
                let name = self.locals.var_name(*var);
                self.indent();
                let _ = writeln!(self.text, "{name} = rc_s{snap}[{slot}];");
            }
        }
        if saved.zero_mem {
            for (lo, hi) in &u.mem {
                self.indent();
                let _ = writeln!(
                    self.text,
                    "memset(rc_m + {lo}, 0, (size_t){} * sizeof *rc_m);",
                    hi - lo
                );
            }
            if let Some(g) = guard {
                self.indent();
                let _ = writeln!(self.text, "rc_mz{g} = 1;");
            }
        } else {
            let mut at = 0;
            for (lo, hi) in &u.mem {
                self.indent();
                let _ = writeln!(
                    self.text,
                    "memcpy(rc_m + {lo}, rc_s{snap}m + {at}, (size_t){} * sizeof *rc_m);",
                    hi - lo
                );
                at += hi - lo;
            }
        }
        if checked {
            self.depth -= 1;
            self.line("} else {");
            self.depth += 1;
            self.node(n)?;
            self.depth -= 1;
            self.line("}");
        }
        if let Some(g) = guard {
            self.indent();
            let _ = writeln!(self.text, "(void)rc_mz{g};");
        }
        Ok(guard)
    }
}
