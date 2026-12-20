//! The structural check of the memory and park-flag statements (#334):
//! `x <=> m[e]`, `x ^= m[e]`, `park`, `parkz`, `wake`, `wakez` and `burn`.
//!
//! A statement's step runs on terms as any other ([`super::Check::run`]),
//! with each memory or flag instance's meaning on the registers:
//!
//! - **An access** (`mxor`, `exch` at an address below `msize`,
//!   `exch-guarded`, `mxor-guarded`) puts the memory word `M` (an opaque
//!   term: the word at the address) in `d` (`d ^ M` for an exclusive or).
//!   Its address register must hold the statement's address, by
//!   position; an exchange must write the variable's own word. An
//!   unguarded access needs an address term proven below `msize`; a guarded one
//!   the guard's `k` equal to `msize`. An unmasked access (#793) takes its
//!   index's term unproven, and an asserted access (#921) its address's,
//!   which the certificates bound ([`super::range`]).
//! - **A flag instance** must be on the variable's word; a park or wake on
//!   its home register (a flag belongs to a register, and the relation
//!   reads a variable's flag from its home); `burn` makes the word 0.
//!
//! Each statement has exactly one such instance, and every other step none,
//! so no other code reads or writes the program's memory or a flag. The
//! step must end with the statement's result in the homes and every other
//! register and data word as at its start, as for any statement. Each
//! instance rests on the lemma of its canonical registers with its `k` the
//! program's `msize` ([`crate::backend_rules_mem`]): the words it covers,
//! renamed, must be the instance's ([`crate::backend_rename`]).

use super::{Cache, Check, Effect, Span, State};
use crate::backend_rules::words;
use crate::backend_terms::{T, expr, xor};
use recant_backend::Step;
use recant_backend::regs::Home;
use recant_backend::rules::{Inst, Meaning, Rule};
use recant_mir::ir::{FlagOp, Instr, MemOp, Value};

/// The opaque memory word an access reads.
const WORD: u32 = u32::MAX - 2;

/// A memory or flag instance met in a step.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Touch {
    /// An access: its kind, its address and the word in `d` before it.
    Access(MemOp, T, T),
    /// A flag instance: what it does, its register and the word there.
    Flag(FlagOp, usize, T),
}

impl Check<'_> {
    /// The meaning of the memory or flag instance `i` of rule `r` (its
    /// registers `n`) on `st`; `next` is the index after its words.
    pub(super) fn mem_inst(
        &mut self,
        r: &Rule,
        i: &Inst,
        n: &[usize],
        st: &mut State,
        next: u32,
    ) -> Result<u32, String> {
        let msize = self.p.layout.msize();
        let d = n[0];
        let access = |op: MemOp, st: &mut State| {
            let before = st.regs[d].clone();
            let addr = crate::backend_terms_shift::normalize_if_mux(&st.regs[n[1]]).into_owned();
            st.regs[d] = match op {
                MemOp::Xor => xor(&before, &T::Atom(WORD)),
                MemOp::Exch => T::Atom(WORD),
            };
            Touch::Access(op, addr, before)
        };
        let touch = match r.meaning {
            Meaning::Mxor | Meaning::Exch => {
                let addr = crate::backend_terms_shift::normalize_if_mux(&st.regs[n[1]]);
                let unmasked = self.below.as_ref() == Some(addr.as_ref());
                if !unmasked && crate::backend_terms::term_max(&addr) >= msize {
                    return Err(format!("{}: an address not proven below msize", i.rule));
                }
                drop(addr);
                let op = match r.meaning {
                    Meaning::Mxor => MemOp::Xor,
                    _ => MemOp::Exch,
                };
                access(op, st)
            }
            Meaning::Guarded(op) => {
                if i.k != msize {
                    return Err(format!(
                        "{}: a guard against {}, not msize {msize}",
                        i.rule, i.k
                    ));
                }
                access(op, st)
            }
            Meaning::GuardedPow2(op) => {
                if i.k != msize {
                    return Err(format!(
                        "{}: a guard against {}, not msize {msize}",
                        i.rule, i.k
                    ));
                }
                if !recant_backend::rules::is_pow2_msize(msize) {
                    return Err(format!(
                        "{}: msize {msize} is not a legal power of two",
                        i.rule
                    ));
                }
                let max_mem =
                    recant_backend::regs::MAX_BASE as usize + recant_backend::regs::DATA_WORDS;
                if self.p.program.machine.mem.len() > max_mem {
                    return Err(format!(
                        "{}: physical memory {} exceeds {max_mem}",
                        i.rule,
                        self.p.program.machine.mem.len()
                    ));
                }
                access(op, st)
            }
            Meaning::Flag(op) => {
                let before = st.regs[d].clone();
                if op == FlagOp::Burn {
                    st.regs[d] = T::Const(0);
                }
                Touch::Flag(op, d, before)
            }
            _ => return Err(format!("{}: not a memory or flag rule", i.rule)),
        };
        self.touched.push(touch);
        let lemma = Inst {
            k: msize,
            ..i.clone()
        };
        let (canon, pi) = crate::backend_rename::canonical(&lemma);
        crate::backend_rename::renamed(&words(&canon)?, &words(i)?, &pi)
            .map_err(|e| format!("{}: {e}", i.rule))?;
        let canon = Inst {
            k: match r.meaning {
                Meaning::Flag(_) => 0,
                _ => msize,
            },
            ..canon
        };
        self.out.memory.insert(canon);
        Ok(next)
    }

    /// A step of a statement that is no memory or flag statement touches
    /// neither.
    pub(super) fn untouched(&self) -> Result<(), String> {
        match self.touched.first() {
            None => Ok(()),
            Some(t) => Err(format!(
                "a step that is no memory or flag statement has {t:?}"
            )),
        }
    }

    /// Check the memory or flag statement `i` at `pc` against step `s`
    /// (module doc); the index where its code ends.
    pub(super) fn mem_stmt(
        &mut self,
        s: &Step,
        pc: u32,
        i: &Instr,
        (slots, zero_in): (&mut [Value], &[usize]),
        cache: &mut Cache,
    ) -> Result<u32, String> {
        let pos = |v: Value| slots.iter().position(|w| *w == v);
        let start_vals = super::zero::start_vals(self.p.layout.vars(), zero_in);
        let read = |v: Value| pos(v).map(|i| start_vals[i].clone());
        let mut want_vals = start_vals.clone();
        let touched: Vec<usize> = crate::rmir_block::touched(i)
            .into_iter()
            .filter_map(pos)
            .collect();
        let effect = match i {
            Instr::Mem { op, src, addr, .. } => {
                let k = pos(*src).ok_or("the source is not live")?;
                let e = super::by_position(addr, slots).ok_or("not live")?;
                Effect::Access(*op, k, e)
            }
            Instr::Flag { op, src, .. } => {
                Effect::Flag(*op, pos(*src).ok_or("the source is not live")?)
            }
            _ => return Err("not a memory or flag statement".into()),
        };
        let below = match i {
            Instr::Mem { addr, .. } => self.unmasked(s, addr, slots),
            _ => None,
        };
        let (k, dst, touch) = match i {
            Instr::Mem { op, dst, src, addr } => {
                let k = pos(*src).ok_or("the source is not live")?;
                let taken = below.as_ref().map_or(addr, |b| &b.1);
                let a = expr(taken, &read).ok_or("the address reads a value that is not live")?;
                let atom = start_vals[k].clone();
                let new = match op {
                    MemOp::Xor => xor(&atom, &T::Atom(WORD)),
                    MemOp::Exch => T::Atom(WORD),
                };
                want_vals[k] = new;
                (k, *dst, Touch::Access(*op, a, atom))
            }
            Instr::Flag { op, dst, src } => {
                let k = pos(*src).ok_or("the source is not live")?;
                if *op == FlagOp::Burn {
                    want_vals[k] = T::Const(0);
                }
                let r = match (op, self.p.layout.home(k)) {
                    (FlagOp::Park { .. } | FlagOp::Wake { .. }, Home::Reg(r)) => r.index(),
                    (FlagOp::Park { .. } | FlagOp::Wake { .. }, Home::Word(_)) => {
                        return Err("a park or wake of a variable in the frame".into());
                    }
                    _ => usize::MAX,
                };
                (k, *dst, Touch::Flag(*op, r, start_vals[k].clone()))
            }
            _ => return Err("not a memory or flag statement".into()),
        };
        let in_cache = *cache;
        let start = self.start_cached_zero(T::Const(0), &in_cache, zero_in);
        self.below = match (&below, &touch) {
            (Some(_), Touch::Access(_, a, _)) => Some(a.clone()),
            _ => None,
        };
        let (below, below_expr) = match below.map(|b| b.0) {
            Some(super::range::BoundKind::Slot(i, o, k)) => (Some((i, o, k)), None),
            Some(super::range::BoundKind::Expr(e, k)) => (None, Some((e, k))),
            None => (None, None),
        };
        let ran = self.run(s, pc, start);
        self.below = None;
        let (end, mut got) = ran?;
        crate::backend_terms_shift::normalize_mux_state(&mut got.regs, &mut got.mem);
        let found = match (self.touched.as_slice(), &touch) {
            ([Touch::Flag(op, r, w)], Touch::Flag(o, home, a)) => {
                op == o && w == a && (*home == usize::MAX || r == home)
            }
            ([one], _) => *one == touch,
            _ => false,
        };
        if !found {
            return Err(format!(
                "{:?}: the memory or flag instances {:?} are not the statement's {touch:?}",
                s.at, self.touched
            ));
        }
        let (out_cache, want) = self.discover_out_cache(&got, &want_vals, (s.at, &in_cache))?;
        if got != want {
            return Err(format!(
                "{:?}: the instances do not compose to the statement: {got:?}, want {want:?}",
                s.at
            ));
        }
        let stops = self.stops(&touched, in_cache, zero_in)?;
        self.out.spans.insert(
            pc,
            Span {
                end,
                effect,
                stops,
                in_cache,
                out_cache,
                zero_in: zero_in.to_vec(),
                zero_out: Vec::new(),
                below,
                below_expr,
            },
        );
        *cache = out_cache;
        slots[k] = dst;
        Ok(end)
    }
}
