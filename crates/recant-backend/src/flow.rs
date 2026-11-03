//! Control flow: one procedure's blocks laid out as PISA-T code, with a
//! branch/come-from pair for every R-MIR label (crate README, Control
//! flow).
//!
//! The blocks are laid out in their R-MIR order, the `begin` block first. A
//! label whose landing block comes right after its jumping block falls
//! through: it has no instruction. Every other label is a branch at the
//! jump (`BNZ` or `BRA`, asm label `P_sL`) and a come-from at the landing
//! (`CBNZ` or `CBRA`, asm label `P_tL`), which share the offset.
//!
//! - **A conditional jump** `c -> L1 L2` computes `X` into the condition
//!   register and branches with `BNZ` on it. `X` is `c` when `L2` falls
//!   through or neither does (then a `BRA` to `L2` follows), and `!c` when
//!   `L1` falls through. Each of the two landings is a `CBRA` (none when
//!   the label falls through), then the inverse of `X`'s code, which clears
//!   the register: on the `BNZ` path it holds `X`, on the other path `X` is
//!   0. Run backward, the landing recomputes `X` and the `BNZ` is the
//!   come-from that checks it: a nonzero `X` must come with BR set, a zero
//!   one with BR = 0, else `TCome`. That is the inverse program's entry
//!   assertion.
//! - **A conditional entry** `L1 L2 <- c` is a `CBNZ` on the condition
//!   register, which both jumps to it computed: `X` is nonzero exactly when
//!   control comes by the jumping label (`X` is `c` when that label is
//!   `L1`, `!c` when it is `L2`). The other label falls through; when
//!   neither does, `L2` lands on a `CBRA` just before the `CBNZ`, which
//!   nothing falls into. After the `CBNZ`, the inverse of `X`'s code
//!   clears the register. A false assertion is a `CBNZ` that sees a nonzero
//!   register with BR = 0 or a zero register with BR set: it stops with
//!   `TCome`. Run backward, the `CBNZ` branches on the recomputed `X`, the
//!   inverse program's conditional jump.
//!
//! R-MIR forbids a conditional jump straight to a conditional entry, so
//! each label has at most one of the two.

use crate::op::{Op, inverse};
use crate::regs::{LAST_FREE, Layout, link, stack};
use crate::select::{Mode, Sel};
use crate::spill::{V, assign};
use crate::{Error, Target};
use recant_mir::ir::{Block, Expr, Fork, Instr, Label, Link, Proc, Value};
use std::collections::HashMap;
use std::fmt::Write;

/// How a two-way link uses its labels: the label that branches (or jumps
/// to the `CBNZ`), whether `X` is the negated condition, and the label that
/// needs a separate `BRA`/`CBRA` (neither label falls through).
struct Plan {
    jump: Label,
    negate: bool,
    other: Option<Label>,
}

/// The emitted code of one procedure.
pub struct Emitted {
    /// The assembly text.
    pub text: String,
    /// The label pairs `(a, b)` of every `ADDI r31, a - b` (call and return
    /// offsets), whose distance must fit a signed 16-bit immediate.
    pub links: Vec<(String, String)>,
    /// The temporary slots its code uses ([`crate::spill::Assigned`]).
    pub slots: u32,
}

/// The code of one procedure.
pub struct ProcCode<'a> {
    prefix: String,
    target: Target,
    blocks: Vec<&'a Block>,
    src: HashMap<Label, usize>,
    dst: HashMap<Label, usize>,
    layout: Layout,
    /// The temporary slots used so far.
    temp_slots: u32,
    calls: bool,
    sites: usize,
    out: String,
    links: Vec<(String, String)>,
    /// The value in each variable register, in the block being emitted.
    slots: Vec<Value>,
}

/// One line of code: an optional asm label and an instruction.
fn line(out: &mut String, label: Option<&str>, ins: &str) {
    match label {
        Some(l) => _ = writeln!(out, "{l}: {ins}"),
        None => _ = writeln!(out, "    {ins}"),
    }
}

impl<'a> ProcCode<'a> {
    /// Emit `p` as the procedure `target` (its asm labels start with
    /// `target`'s prefix).
    pub fn emit(p: &'a Proc, target: Target, layout: Layout) -> Result<Emitted, Error> {
        let begin = p
            .blocks
            .iter()
            .position(|b| matches!(b.head, Link::Ends(_)))
            .unwrap_or(0);
        let mut blocks = vec![&p.blocks[begin]];
        blocks.extend(
            p.blocks
                .iter()
                .enumerate()
                .filter(|(k, _)| *k != begin)
                .map(|(_, b)| b),
        );
        let (mut src, mut dst) = (HashMap::new(), HashMap::new());
        for (k, b) in blocks.iter().enumerate() {
            src.extend(b.tail.labels().iter().map(|l| (*l, k)));
            dst.extend(b.head.labels().iter().map(|l| (*l, k)));
        }
        let calls = p
            .blocks
            .iter()
            .any(|b| b.body.iter().any(|i| matches!(i, Instr::Call { .. })));
        let mut c = ProcCode {
            prefix: target.prefix(),
            target,
            blocks,
            src,
            dst,
            layout,
            temp_slots: 0,
            calls,
            sites: 0,
            out: String::new(),
            links: Vec::new(),
            slots: Vec::new(),
        };
        for k in 0..c.blocks.len() {
            let b = c.blocks[k];
            c.head(&b.head)?;
            for i in &b.body {
                c.instr(i)?;
            }
            c.tail(&b.tail)?;
        }
        Ok(Emitted {
            text: c.out,
            links: c.links,
            slots: c.temp_slots,
        })
    }

    /// `ADDI r31, a - b`.
    fn link_offset(&mut self, a: String, b: String) {
        line(&mut self.out, None, &format!("ADDI {}, {a} - {b}", link()));
        self.links.push((a, b));
    }

    fn asm(&self, kind: char, l: Label) -> String {
        format!("{}_{kind}{}", self.prefix, l.0)
    }

    fn falls(&self, l: Label) -> bool {
        match (self.src.get(&l), self.dst.get(&l)) {
            (Some(s), Some(d)) => *d == s + 1,
            _ => false,
        }
    }

    /// The plan of a conditional jump or entry with these labels.
    fn plan(&self, labels: [Label; 2]) -> Plan {
        let [l1, l2] = labels;
        match (self.falls(l1), self.falls(l2)) {
            (_, true) => Plan {
                jump: l1,
                negate: false,
                other: None,
            },
            (true, false) => Plan {
                jump: l2,
                negate: true,
                other: None,
            },
            (false, false) => Plan {
                jump: l1,
                negate: false,
                other: Some(l2),
            },
        }
    }

    /// The code that computes `X` (the condition of `f`, negated as `plan`
    /// says) into the condition register, reading `f`'s values from their
    /// variables' homes.
    fn cond_code(&mut self, f: &Fork, plan: &Plan) -> Result<Vec<Op>, Error> {
        let x = match plan.negate {
            true => Expr::Not(Box::new(f.cond.clone())),
            false => f.cond.clone(),
        };
        let vals = f.values.clone();
        let reg = move |v: Value| V::Var(vals.iter().position(|w| *w == v).unwrap_or(0));
        self.select(&reg, |s| s.xor_into(V::Cond, &x))
    }

    /// The code `sel` selects, on PISA-T registers: in
    /// [`Mode::Uncompute`] with as many temporaries as the registers from
    /// the first temporary to r29 hold; when that fails, in [`Mode::Keep`]
    /// in a spilled layout (crate::select).
    fn select(
        &mut self,
        reg: &dyn Fn(Value) -> V,
        sel: impl Fn(&mut Sel),
    ) -> Result<Vec<Op>, Error> {
        let cap = LAST_FREE + 1 - self.layout.first_temp();
        let mut modes = vec![Mode::Uncompute { cap }];
        if self.layout.is_spilled() {
            modes.push(Mode::Keep);
        }
        let mut need = 0;
        for mode in modes {
            let mut s = Sel::new(reg, mode);
            sel(&mut s);
            match s.finish() {
                Ok(code) => return self.assign(&code),
                Err(n) => need = n,
            }
        }
        Err(Error::TooManyTemporaries {
            vars: self.layout.vars(),
            need,
        })
    }

    /// `code` on PISA-T registers ([`crate::spill::assign`]).
    fn assign(&mut self, code: &[Op<V>]) -> Result<Vec<Op>, Error> {
        let a = assign(code, self.layout)?;
        self.temp_slots = self.temp_slots.max(a.slots);
        Ok(a.ops)
    }

    fn ops(&mut self, ops: &[Op]) {
        for o in ops {
            _ = writeln!(self.out, "{o}");
        }
    }

    /// The register of a live value.
    fn reg(&self, v: Value) -> usize {
        self.slots.iter().position(|w| *w == v).unwrap_or(0)
    }

    /// The values must be in their variable registers, in store order.
    fn in_order(&self, vs: &[Value]) -> Result<(), Error> {
        match self.slots == vs {
            true => Ok(()),
            false => Err(Error::OutOfOrder {
                proc: self.prefix.clone(),
            }),
        }
    }

    fn head(&mut self, head: &Link) -> Result<(), Error> {
        self.slots = head.values().to_vec();
        let (cond, lk, sp) = (self.layout.cond(), link(), stack());
        match head {
            Link::Ends(_) if self.target == Target::Main => {
                // the stack starts past the frame (regs)
                if self.layout.frame() > 0 {
                    let f = self.layout.frame();
                    line(&mut self.out, None, &format!("ADDI {sp}, {f}"));
                }
            }
            Link::Ends(_) => {
                let entry = format!("{}_entry", self.prefix);
                line(&mut self.out, Some(&entry), &format!("SWAPBR {lk}"));
                if self.calls {
                    line(&mut self.out, None, &format!("ADDI {sp}, 1"));
                    line(&mut self.out, None, &format!("EXCH {lk}, [{sp}]"));
                }
            }
            Link::Jump(l, _) => {
                if !self.falls(*l) {
                    let (t, s) = (self.asm('t', *l), self.asm('s', *l));
                    line(&mut self.out, Some(&t), &format!("CBRA {s}"));
                }
                if let Link::Fork(f) = &self.blocks[self.src[l]].tail {
                    let plan = self.plan(f.labels);
                    let code = self.cond_code(f, &plan)?;
                    self.ops(&inverse(&code));
                }
            }
            Link::Fork(g) => {
                let plan = self.plan(g.labels);
                if let Some(o) = plan.other {
                    let (t, s) = (self.asm('t', o), self.asm('s', o));
                    line(&mut self.out, Some(&t), &format!("CBRA {s}"));
                }
                let (t, s) = (self.asm('t', plan.jump), self.asm('s', plan.jump));
                let code = self.cond_code(g, &plan)?;
                line(&mut self.out, Some(&t), &format!("CBNZ {cond}, {s}"));
                self.ops(&inverse(&code));
            }
        }
        Ok(())
    }

    fn tail(&mut self, tail: &Link) -> Result<(), Error> {
        self.in_order(tail.values())?;
        let (cond, lk, sp) = (self.layout.cond(), link(), stack());
        match tail {
            Link::Ends(_) if self.target == Target::Main => {
                if self.layout.frame() > 0 {
                    let f = self.layout.frame();
                    line(&mut self.out, None, &format!("ADDI {sp}, -{f}"));
                }
                line(&mut self.out, Some("main_halt"), "HALT");
            }
            Link::Ends(_) => {
                if self.calls {
                    line(&mut self.out, None, &format!("EXCH {lk}, [{sp}]"));
                    line(&mut self.out, None, &format!("ADDI {sp}, -1"));
                }
                let p = self.prefix.clone();
                self.link_offset(format!("{p}_exit"), format!("{p}_entry"));
                line(&mut self.out, None, &format!("NEG {lk}"));
                line(
                    &mut self.out,
                    Some(&format!("{p}_exit")),
                    &format!("SWAPBR {lk}"),
                );
            }
            Link::Jump(l, _) => {
                if let Link::Fork(g) = &self.blocks[self.dst[l]].head {
                    let plan = self.plan(g.labels);
                    let code = self.cond_code(g, &plan)?;
                    self.ops(&code);
                }
                if !self.falls(*l) {
                    let (s, t) = (self.asm('s', *l), self.asm('t', *l));
                    line(&mut self.out, Some(&s), &format!("BRA {t}"));
                }
            }
            Link::Fork(f) => {
                let plan = self.plan(f.labels);
                let code = self.cond_code(f, &plan)?;
                self.ops(&code);
                let (s, t) = (self.asm('s', plan.jump), self.asm('t', plan.jump));
                line(&mut self.out, Some(&s), &format!("BNZ {cond}, {t}"));
                if let Some(o) = plan.other {
                    let (s, t) = (self.asm('s', o), self.asm('t', o));
                    line(&mut self.out, Some(&s), &format!("BRA {t}"));
                }
            }
        }
        Ok(())
    }

    fn instr(&mut self, i: &Instr) -> Result<(), Error> {
        match i {
            Instr::Update { op, dst, src, e } => {
                let k = self.reg(*src);
                let slots = self.slots.clone();
                let reg = move |v: Value| V::Var(slots.iter().position(|w| *w == v).unwrap_or(0));
                let code = self.select(&reg, |s| s.update(*op, V::Var(k), e))?;
                self.ops(&code);
                self.slots[k] = *dst;
            }
            Instr::Swap { dst, src } => {
                let (a, b) = (self.reg(src.0), self.reg(src.1));
                let code = self.assign(&[Op::Swap(V::Var(a), V::Var(b))])?;
                self.ops(&code);
                self.slots[a] = dst.0;
                self.slots[b] = dst.1;
            }
            Instr::Call {
                dir,
                proc,
                args,
                results,
            } => {
                self.in_order(args)?;
                let lk = link();
                let callee = Target::Proc(*proc, *dir).prefix();
                let site = format!("{}_c{}", self.prefix, self.sites);
                self.sites += 1;
                self.link_offset(format!("{callee}_entry"), site.clone());
                line(&mut self.out, Some(&site), &format!("SWAPBR {lk}"));
                self.link_offset(format!("{callee}_exit"), site);
                self.slots.clone_from(results);
            }
        }
        Ok(())
    }
}
