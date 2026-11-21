//! The forward claim of a segment of a backend simulation certificate
//! ([`crate::sim_backend::backend`]): where the R-MIR run of the block goes,
//! and what the PISA-T run must do there (reach the next block's start
//! related to its words, end clean, stop with `TCome` where the R-MIR run
//! stops with `SAssert`, or fill the stack).

use crate::backend_cert::BackendError;
use crate::machine::{self, Code};
use crate::pisa::Why;
use crate::pisa_hook::Ends;
use crate::pisa_merge::{Merged, merged};
use crate::pisa_stack::Stack;
use crate::pisa_word::{Val, Words};
use crate::rmir_block::{Called, Exit, Snap, Via};
use crate::sim_backend::{Mode, Query};
use crate::sim_call::{Made, Note};
use crate::sim_relation::Frame;
use crate::sim_state::CutState;
use crate::smtlib::{and, app, lit, not, or};
use recant_backend::regs::{LINK_WORDS, stack};
use recant_mir::ir::{Instr, Link, Proc};
use std::collections::BTreeMap;

/// Where an R-MIR segment goes.
pub(crate) enum Goes {
    /// The start of this block with these words.
    Reach(usize, Vec<String>),
    /// The code's end with these words.
    End(Vec<String>),
    /// A false assertion at the next block's entry, with the state
    /// before it (a run of words alone).
    Assert(Snap),
    /// Call `j` stops with `SAssert` (with flags and memory: with any
    /// core stop).
    CalleeAssert(usize),
    /// With flags and memory: the block's own stop, its code and the state
    /// before its statement ([`crate::sim_state`]), and a body statement's
    /// code `[start, end)`, where its stop must be.
    Stop(String, Snap, Option<(u32, u32)>),
}

impl Query<'_> {
    /// The forward claims of a segment of code `ci`: for each place `goes`
    /// says the R-MIR run goes, under its guard, what the PISA-T run that
    /// ended in `ends` must do there; and what each call site must meet
    /// (`made`). The code's entry frame is `entry`, a block start's `body`.
    pub(crate) fn forward(
        &self,
        w: &mut Words,
        ci: usize,
        (ends, made): (&Ends, Made),
        (goes, state): (Vec<(String, Goes)>, &CutState),
        (entry, body): (&Frame, Option<&Frame>),
    ) -> Result<Vec<String>, BackendError> {
        // with flags and memory, a cut holds the R-MIR run's too
        let with = |m: &Merged, r: String| match state {
            None => r,
            Some((parks, mem)) => {
                let mut all = vec![r];
                all.extend(self.cut_state(m, parks, mem));
                and(&all)
            }
        };
        let code = &self.rel.codes[ci];
        let p = &code.proc;
        let calls = p
            .blocks
            .iter()
            .any(|b| b.body.iter().any(|i| matches!(i, Instr::Call { .. })));
        let full = or(&self.full(ends, &made.notes, calls));
        // the inverse's blocks start at body ends, and it ends where the
        // code starts (`crate::sim_inverse`)
        let (starts, end, inverse) = match self.mode {
            Mode::Inverse => (&self.inverse[ci].starts, code.begin_start(), true),
            _ => (&code.starts, Some(code.exit), false),
        };
        let mut claims = Vec::new();
        for (g, go) in goes {
            let holds = match go {
                Goes::Reach(j, ws) => {
                    let arrived = self.arrived(w, ends, starts[j]);
                    match (arrived, body) {
                        (Some(m), Some(f)) => with(&m, self.rel.related(self.img.mem, &m, &ws, f)),
                        _ => "false".to_string(),
                    }
                }
                Goes::End(ws) if code.entry.is_none() => {
                    // backward, past index 0 (`TPc` before it), as the
                    // whole-run `backend backward` ends
                    let halt: Vec<_> = ends
                        .stops
                        .iter()
                        .filter(|t| match inverse {
                            false => t.why == Why::THalt && t.m.pc == code.exit,
                            true => t.why == Why::TPc && t.m.pc == 0,
                        })
                        .filter(|t| t.m.br == 0)
                        .collect();
                    match halt.is_empty() {
                        true => "false".to_string(),
                        false => {
                            let clean = Frame {
                                sp: Val::C(0),
                                link: Val::C(0),
                                stack: None,
                            };
                            let m = merged(w, &halt);
                            with(&m, self.rel.related(self.img.mem, &m, &ws, &clean))
                        }
                    }
                }
                Goes::End(ws) => {
                    let at = end.and_then(|e| self.arrived(w, ends, e));
                    match (at, &entry.stack, &entry.link) {
                        (Some(m), Some(st), Val::T(l)) => {
                            let back = code.back().unwrap_or(0);
                            let exit = Frame {
                                sp: Val::C(0),
                                link: Val::T(app("bvsub", &[&lit(32, u64::from(back)), l])),
                                stack: Some(Stack {
                                    words: BTreeMap::new(),
                                    ..st.clone()
                                }),
                            };
                            with(&m, self.rel.related(self.img.mem, &m, &ws, &exit))
                        }
                        _ => "false".to_string(),
                    }
                }
                Goes::Assert(snap) => {
                    self.stops_as(w.s, &ends.stops, (&Code::Assert.lit(), &snap), None)?
                }
                Goes::Stop(code, snap, at) => {
                    self.stops_as(w.s, &ends.stops, (&code, &snap), at)?
                }
                Goes::CalleeAssert(j) => or(&ends
                    .notes
                    .iter()
                    .filter(|(_, n)| made.notes[*n] == Note::Assert(j))
                    .map(|(g, _)| g.clone())
                    .collect::<Vec<_>>()),
            };
            claims.push(app("=>", &[&g, &or(&[full.clone(), holds])]));
        }
        claims.extend(made.obligations);
        Ok(claims)
    }

    /// Where the R-MIR run of a block goes, each under its guard (a call
    /// that runs out of fuel goes nowhere: no claim).
    pub(crate) fn goes(
        &mut self,
        w: &mut Words,
        p: &Proc,
        calls: &[Called],
        exit: &Exit,
        words: Vec<String>,
    ) -> Result<Vec<(String, Goes)>, BackendError> {
        let mut out = Vec::new();
        let mut ok = Vec::new();
        for (j, c) in calls.iter().enumerate() {
            let mut g = ok.clone();
            g.push(c.assert.clone());
            out.push((and(&g), Goes::CalleeAssert(j)));
            ok.push(c.ok.clone());
        }
        let ok = and(&ok);
        let lands = |l| {
            p.blocks
                .iter()
                .position(|b| b.head.labels().contains(&l))
                .ok_or_else(|| {
                    BackendError::Mismatch(format!("{}: L{} lands nowhere", p.name, l.0))
                })
        };
        let next = |w: &mut Words, g: String, l, out: &mut Vec<(String, Goes)>| {
            let j = lands(l)?;
            let a = self
                .blocks
                .assertion(w.s, &p.name, &p.blocks[j].head, &Via::Label(l), &words)
                .map_err(BackendError::Rmir)?;
            out.push((and(&[g.clone(), a.clone()]), Goes::Reach(j, words.clone())));
            // the state before it: the words, each live, no memory
            let head = &p.blocks[j].head;
            let touches = match head {
                Link::Fork(f) => crate::rmir_block::reads(&f.cond)
                    .into_iter()
                    .filter_map(|v| head.values().iter().position(|x| *x == v))
                    .collect(),
                _ => Vec::new(),
            };
            let snap = Snap {
                words: words.clone(),
                parks: vec![machine::live(); words.len()],
                mem: None,
                touches,
            };
            out.push((and(&[g, not(&a)]), Goes::Assert(snap)));
            Ok::<_, BackendError>(())
        };
        match exit {
            Exit::End => out.push((ok, Goes::End(words.clone()))),
            Exit::Jump(l) => next(w, ok, *l, &mut out)?,
            Exit::Fork { labels, first, .. } => {
                next(w, and(&[ok.clone(), first.clone()]), labels[0], &mut out)?;
                next(w, and(&[ok, not(first)]), labels[1], &mut out)?;
            }
        }
        Ok(out)
    }

    /// The paths that reached the cut `pc`, merged.
    pub(crate) fn arrived(&self, w: &mut Words, ends: &Ends, pc: u32) -> Option<Merged> {
        let at: Vec<_> = ends.cuts.iter().filter(|c| c.m.pc == pc).collect();
        (!at.is_empty()).then(|| merged(w, &at))
    }

    /// The guards of the paths that fill the stack: a callee that does, or
    /// the activation's own link word past the memory (at most
    /// `regs::LINK_WORDS` above its base, and only in a code that calls: a
    /// code without call sites takes no stack word, so it never fills it).
    fn full(&self, ends: &Ends, notes: &[Note], calls: bool) -> Vec<String> {
        let sp = stack().bits();
        let mem = ends.stops.iter().filter(|t| {
            calls
                && t.why == Why::TMem
                && t.m.stack.is_some()
                && matches!(t.instr.name, "IExch" | "IMxor")
                && t.instr.field("a") == Ok(sp)
                && matches!(t.m.reg(sp), Val::C(k) if k <= LINK_WORDS)
        });
        let notes = ends.notes.iter().filter(|(_, n)| notes[*n] == Note::Full);
        mem.map(|t| t.guard.clone())
            .chain(notes.map(|(g, _)| g.clone()))
            .collect()
    }
}
