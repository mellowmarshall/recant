//! One segment of a backend simulation certificate
//! ([`crate::sim_backend`]): a code's segments, the `begin` block's first,
//! each block's R-MIR run against its PISA-T run from the related machine,
//! and the claim of each.

use crate::backend_cert::BackendError;
use crate::pisa;
use crate::pisa_stack::Stack;
use crate::pisa_word::{Val, Words};
use crate::rmir_state::Side;
use crate::rmir_word::Known;
use crate::sim_backend::{Mode, Query};
use crate::sim_call::{Cut, Made, Segment};
use crate::sim_forward::Goes;
use crate::sim_relation::Frame;
use crate::smtlib::{Sort, and, app, lit, or};
use recant_backend::regs::{link, stack};
use recant_mir::ir::Link;
use std::collections::BTreeMap;

impl Query<'_> {
    pub(crate) fn declare(&mut self, w: &mut Words, name: String, sort: Sort) -> String {
        let n = w.s.declare(&name, sort);
        self.inputs.push(n.clone());
        n
    }

    /// Every segment of code `ci`, the `begin` block's first.
    pub(crate) fn code(&mut self, w: &mut Words, ci: usize) -> Result<(), BackendError> {
        let code = &self.rel.codes[ci];
        let entry = match code.entry {
            None => Frame {
                sp: Val::C(0),
                link: Val::C(0),
                stack: None,
            },
            Some(_) => {
                let base = self.declare(w, format!("c{ci}_base"), Sort::Bv(32));
                let l = self.declare(w, format!("c{ci}_link"), Sort::Bv(32));
                self.facts
                    .push(app("bvule", &[&lit(32, u64::from(self.frame)), &base]));
                self.facts
                    .push(app("bvult", &[&base, &lit(32, self.img.mem as u64)]));
                Frame {
                    sp: Val::C(0),
                    link: Val::T(l),
                    stack: Some(Stack {
                        reg: stack().bits(),
                        base,
                        frame: self.frame,
                        words: BTreeMap::new(),
                    }),
                }
            }
        };
        let blocks = match self.mode {
            Mode::Inverse => &self.inverse[ci].proc.blocks,
            _ => &code.proc.blocks,
        };
        let begin = blocks
            .iter()
            .position(|b| matches!(b.head, Link::Ends(_)))
            .ok_or_else(|| BackendError::Mismatch(format!("{}: no begin block", code.proc.name)))?;
        let mut body: Option<Frame> = None;
        let others = (0..blocks.len()).filter(|k| *k != begin);
        // a threaded block has no segment (#791): the inverse's block `i`
        // mirrors the code's `n - 1 - i`
        let (n, mode) = (blocks.len(), self.mode);
        let threaded = |k: usize| match mode {
            Mode::Inverse => code.threaded.contains(&(n - 1 - k)),
            _ => code.threaded.contains(&k),
        };
        let order: Vec<usize> = [begin].into_iter().chain(others).collect();
        let order: Vec<usize> = order.into_iter().filter(|k| !threaded(*k)).collect();
        for k in order {
            let start = match (k == begin, &body) {
                (true, _) => entry.clone(),
                (false, Some(f)) => f.clone(),
                // backward, every path from the code's end can stop first
                // (an access with msize 0): no run reaches another block,
                // so no other segment runs
                (false, None) if self.mode == Mode::Inverse => {
                    w.s.comment(&format!("c{ci}: no path from the end reaches a block"));
                    break;
                }
                (false, None) => {
                    return Err(BackendError::Mismatch(format!(
                        "{}: no path from the entry reaches a block start",
                        code.proc.name
                    )));
                }
            };
            self.segment(w, ci, k, (&start, &entry), &mut body)?;
        }
        Ok(())
    }

    /// The segment of block `k` of code `ci` from the frame `start` (the
    /// code's entry frame is `entry`); the first segment sets the frame
    /// `body` every block start keeps.
    pub(crate) fn segment(
        &mut self,
        w: &mut Words,
        ci: usize,
        k: usize,
        (start, entry): (&Frame, &Frame),
        body: &mut Option<Frame>,
    ) -> Result<(), BackendError> {
        let on = (self.rel, self.inverse, self.spans);
        let sides = crate::sim_inverse::sides(on, self.mode, ci, k);
        let (p, blk) = (sides.proc, &sides.proc.blocks[k]);
        let code_entry = self.rel.codes[ci].entry;
        let target = self.rel.codes[ci].target;
        let tag = format!("c{ci}_b{k}");
        let words: Vec<String> = (0..blk.head.values().len())
            .map(|i| self.declare(w, format!("{tag}_x{i}"), Sort::Bv(32)))
            .collect();
        // the R-MIR side
        let mut cut = Cut {
            tag: tag.clone(),
            calls: Vec::new(),
            inputs: Vec::new(),
        };
        let st = self
            .msize
            .map(|n| crate::sim_state::entry(self, w, &tag, n));
        let ran = match &st {
            None => self.blocks.run(w.s, &mut cut, &p.name, blk, &words),
            Some(e) => {
                let side = Side::machine(blk.head.values(), &e.parks, Some(e.mem.clone()));
                self.blocks
                    .run_in(w.s, &mut cut, &p.name, blk, &words, side)
            }
        }
        .map_err(BackendError::Rmir)?;
        self.inputs.append(&mut cut.inputs);
        let returned = crate::sim_state::returned(&self.rel.homes, &cut.calls);
        let state = st.as_ref().map(|_| (ran.parks.clone(), ran.mem.clone()));
        let goes = match &st {
            None => self.goes(w, p, &ran.calls, &ran.exit, ran.words)?,
            // each body statement's code, where it has a span
            Some(_) => self.goes_machine(w, p, &ran, &sides.own)?,
        };
        // the entry-zero contract: each block reached meets its zero set
        let mut zero_claims: Vec<String> = goes
            .iter()
            .filter_map(|(g, x)| match x {
                Goes::Reach(j, ws) => crate::sim_zero::reach(self.compiled, ci, (g, *j, ws)),
                _ => None,
            })
            .collect();
        // the range contract (#793): each block reached meets its facts
        zero_claims.extend(goes.iter().filter_map(|(g, x)| match x {
            Goes::Reach(j, ws) => crate::sim_range::reach(self.compiled, target, (g, *j, ws)),
            _ => None,
        }));
        // the PISA-T side
        let (cuts, at) = (&sides.cuts, sides.start);
        let mut hook = Segment {
            dir: sides.dir,
            cuts,
            end: sides.end,
            callees: &self.callees,
            sites: sides.sites,
            calls: &cut.calls,
            homes: &self.rel.homes,
            reg_mask: self.rel.reg_mask,
            word_vars: &self.rel.word_vars,
            frame: self.frame,
            start: self.start,
            mem: self.img.mem,
            cond: self.layout.cond().bits(),
            msize: self.msize,
            made: Made::default(),
            first: self.layout.first_temp(),
            spans: self.spans,
            jumps: self.jumps,
            links: self.links,
            transfers: self.transfers,
            landings: self.landings,
            back_stops: self.back_stops,
            parks: self.parks,
            ends: &self.ends,
            known: Known::default(),
            fell_back: 0,
            paths_run: 0,
            links_run: 0,
            transfers_run: 0,
            exchs_run: 0,
            taken: 0,
            guarded: 0,
            stopped: 0,
        };
        let mut m = self.rel.machine(at, &words, start);
        if let Some(e) = &st {
            crate::sim_state::put(&self.rel.homes, &mut m, &e.parks, &e.data);
        }
        // backward, `main`'s end: the word there stops the forward run
        let halts = match (self.mode, code_entry, matches!(blk.head, Link::Ends(_))) {
            (Mode::Inverse, None, true) => Some(self.halts(w, &m)?),
            _ => None,
        };
        let ends = pisa::run_hooked_ranked(
            w,
            self.img,
            &self.ranks,
            sides.dir,
            vec![("true".to_string(), m)],
            &mut hook,
        )
        .map_err(BackendError::Pisa)?;
        let (made, known) = (hook.made, hook.known);
        zero_claims.extend(made.zero.iter().cloned());
        let fell = [
            hook.fell_back,
            hook.paths_run,
            hook.links_run,
            hook.transfers_run,
            hook.exchs_run,
            hook.taken,
            hook.guarded,
            hook.stopped,
        ];
        let fell = self.fell_back.get().with(&fell);
        self.fell_back.set(fell);
        if body.is_none() {
            *body = ends
                .cuts
                .iter()
                .find(|c| cuts.contains(&c.m.pc) && Some(c.m.pc) != sides.end)
                .map(|c| Frame {
                    sp: c.m.reg(stack().bits()),
                    link: c.m.reg(link().bits()),
                    stack: c.m.stack.clone(),
                });
        }
        // the claims
        let stuck = crate::sim_range::stuck(p, k);
        let runs = self.premise(w, (&tag, stuck), &goes, st.as_ref().map(|_| &ran.events));
        let claims = match self.mode {
            Mode::Forward | Mode::Inverse => {
                self.forward(w, ci, (&ends, made), (goes, &state), (entry, body.as_ref()))?
            }
            Mode::Backward => {
                let back = st
                    .as_ref()
                    .map(|e| (e.parks.clone(), Some(e.data.array.clone())));
                self.backward(w, ci, k, (ends, made, known), (&words, start, &back))?
            }
        };
        let mut claims = claims;
        claims.extend(halts);
        claims.extend(zero_claims);
        // a block start's frame: its stack words are in the memory
        let begin = matches!(blk.head, Link::Ends(_));
        let mut assumed = vec![match begin {
            true => "true".to_string(),
            false => start.in_memory(self.img.mem),
        }];
        // the entry-zero contract: the block's zero set of its words
        let zs = crate::sim_zero::assumed(self.compiled, ci, k, begin);
        assumed.extend(
            zs.iter()
                .filter_map(|i| words.get(*i))
                .map(|x| crate::sim_zero::is_zero(x)),
        );
        // the range facts (#793, #1063): `main`'s `begin` its premise, a
        // called code's nothing, others their facts
        let range = crate::sim_range::assumed(self.compiled, target, k, begin, &words);
        assumed.extend(range);
        claims.extend(crate::sim_range::begun(
            self.compiled,
            target,
            k,
            begin,
            &words,
        ));
        // each call that returns: the callee's exit relation (#449)
        assumed.extend(returned);
        let assumed = and(&assumed);
        self.claims.push(app("=>", &[&assumed, &and(&claims)]));
        // a block no run reaches (#921) need not run: claimed at its edges
        if !crate::sim_range::dead(self.compiled, target, k) {
            self.runs.push(and(&[assumed, or(&runs)]));
        }
        Ok(())
    }
}

/// The hook of [`Query::halts`]: the first step as the `HALT` lemma says
/// (the words run where there is none), then a cut.
struct Once<'a> {
    transfers: &'a crate::sim_transfer::Transfers,
}

impl crate::pisa_hook::Hook for Once<'_> {
    fn at(
        &mut self,
        _: &mut Words,
        _: &str,
        m: &crate::pisa::Mach,
        fresh: bool,
    ) -> Result<crate::pisa_hook::At, crate::pisa::PisaError> {
        use crate::pisa_hook::At;
        use crate::sim_transfer::Taken;
        Ok(match (fresh, self.transfers.ran(m)) {
            (false, _) => At::Cut,
            (true, Taken::Ran(r)) => At::Replace(r),
            (true, _) => At::Step,
        })
    }
}

impl Query<'_> {
    /// Backward, `main`'s end (#444): the `Bool` that the forward run from
    /// `m`, the machine the inverse starts from at `main`'s end, stops
    /// there with `THalt` and BR 0. So the backward form checks the word
    /// it starts at: a `HALT` (by its lemma, [`crate::backend_transfer`],
    /// or in the words form by the encoding), and a backward run it
    /// certifies starts where a forward run ends.
    fn halts(&self, w: &mut Words, m: &crate::pisa::Mach) -> Result<String, BackendError> {
        let mut hook = Once {
            transfers: self.transfers,
        };
        let start = vec![("true".to_string(), m.clone())];
        let ends = pisa::run_hooked_ranked(
            w,
            self.img,
            &self.ranks,
            recant_mir::ir::Dir::Forward,
            start,
            &mut hook,
        )
        .map_err(BackendError::Pisa)?;
        let halted: Vec<String> = ends
            .stops
            .iter()
            .filter(|t| t.why == crate::pisa::Why::THalt && t.m.pc == m.pc && t.m.br == 0)
            .map(|t| t.guard.clone())
            .collect();
        Ok(or(&halted))
    }
}
