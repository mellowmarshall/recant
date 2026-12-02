//! The backend simulation certificates' state besides the words (#334):
//! the program's data memory, the park flags and the stop codes, for a
//! compiled program that uses them (`Compiled::uses_memory`), in
//! `backend-sim` and `backend-back-sim` ([`crate::sim_backend`]).
//!
//! - **A block start** holds, besides its words, a free flag per variable
//!   in its home register (a variable in the frame is live: the backend
//!   refuses to park one, and the relation asks it of every cut), every
//!   other flag live, and a free array of `msize` words as the program's
//!   memory, on both sides. A cut reached must hold the R-MIR run's flags
//!   and memory the same way ([`crate::backend_machine::flags`],
//!   [`crate::backend_machine::memory`]).
//! - **A stop of the block's own code** ([`Query::goes_machine`]): the R-MIR
//!   block's stop events in run order (each statement's, the tail
//!   condition's, the next block's entry), each with the state before its
//!   statement or condition ([`crate::rmir_block::Snap`]). Where the R-MIR
//!   run stops with code `c`, the PISA-T run must stop at a trap that
//!   stands for `c` (`Compiled::core_stop`, [`crate::backend_machine::matches`])
//!   with that state ([`crate::backend_machine::at_stop`]): each variable's word and flag in its
//!   register; each variable in the frame its word in its frame word, or that
//!   word 0 and the word in a distinct pool register (no variable's home and
//!   not the condition register, #676); and the program's memory. `SFuel` never
//!   happens in a block's own code.
//! - **The premise** ([`Query::premise`]): each segment reaches a cut or
//!   the code's end without a stop, unless it must stop.
//! - **A call** is given the R-MIR call's flags and memory as well as its
//!   words ([`given`], an obligation of the call site), and leaves the
//!   callee's end flags and memory ([`gives`]); the callee may stop with
//!   any core stop, which its own segments cover (their stop state
//!   included). A callee's stop at `SFuel` claims nothing.

use crate::backend_cert::BackendError;
use crate::backend_machine as bm;
use crate::machine::{self, Code, Mem};
use crate::pisa::{Mach, Stop};
use crate::pisa_state::Data;
use crate::pisa_word::Words;
use crate::rmir_block::{Outcome, Ran, Snap, Via};
use crate::sim_backend::Query;
use crate::sim_forward::Goes;
use crate::smtlib::{Script, Sort, and, app, eq, lit, not, or};
use recant_backend::regs::Home;
use recant_mir::ir::{Dir, Proc};

/// The R-MIR run's flags and memory's array at a cut, in a program with
/// memory or flags (`None`: a run of words alone).
pub(crate) type CutState = Option<(Vec<String>, Option<String>)>;

/// A block start's state besides the words: the flags (free in a
/// register, live in the frame) and the memory, for both sides.
pub(crate) struct Entry {
    pub(crate) parks: Vec<String>,
    pub(crate) mem: Mem,
    pub(crate) data: Data,
}

/// The state of the block start `tag` of a program of `msize` words.
pub(crate) fn entry(q: &mut Query, w: &mut Words, tag: &str, msize: u32) -> Entry {
    let mut parks = Vec::new();
    for (i, h) in q.rel.homes.iter().enumerate() {
        parks.push(match h {
            Home::Reg(_) => {
                let f = w.s.declare(&format!("{tag}_f{i}"), machine::PARK);
                q.inputs.push(f.clone());
                f
            }
            Home::Word(_) => machine::live(),
        });
    }
    let array = w.s.declare(&format!("{tag}_mem"), Sort::Mem);
    Entry {
        parks,
        mem: Mem {
            array: array.clone(),
            size: lit(32, u64::from(msize)),
        },
        data: Data { array, size: msize },
    }
}

/// Put the flags `parks` in the home registers of `m` and the memory.
pub(crate) fn put(homes: &[Home], m: &mut Mach, parks: &[String], data: &Data) {
    for (h, f) in homes.iter().zip(parks) {
        if let Home::Reg(r) = h {
            m.park[r.index()] = f.clone();
        }
    }
    m.data = Some(data.clone());
}

/// What a call site must meet besides the words: the call's flags in the
/// home registers (a variable in the frame live), every other flag live,
/// and the call's memory.
pub(crate) fn given(
    homes: &[Home],
    m: &Mach,
    parks: &[String],
    mem: &Option<String>,
) -> Vec<String> {
    let mut want = vec![machine::live(); 32];
    let mut out = Vec::new();
    for (h, f) in homes.iter().zip(parks) {
        match h {
            Home::Reg(r) => want[r.index()] = f.clone(),
            Home::Word(_) => out.push(eq(f, &machine::live())),
        }
    }
    out.extend(
        m.park
            .iter()
            .zip(&want)
            .filter(|(a, b)| a != b)
            .map(|(a, b)| eq(a, b)),
    );
    if let (Some(d), Some(a)) = (&m.data, mem) {
        out.push(eq(&d.array, a));
    }
    out
}

/// The machine at a callee's exit `out` with the call's end flags and
/// memory `o` (every other flag live).
pub(crate) fn gives(homes: &[Home], out: &mut Mach, o: &Outcome, size: u32) {
    for (h, f) in homes.iter().zip(&o.parks) {
        if let Home::Reg(r) = h {
            out.park[r.index()] = f.clone();
        }
    }
    out.data = o.mem.clone().map(|array| Data { array, size });
}

/// What a call's outcome holds when the callee returns, besides its words
/// and its home registers' flags (#449): each variable in the frame live.
/// The callee's own segments claim it of the R-MIR run at every cut, its
/// exit included ([`crate::backend_machine::flags`]), from a start where it
/// holds ([`entry`]; the call site's obligation, [`given`]). So it is part
/// of the callee's exit relation, as the end words in the homes are.
pub(crate) fn returned(homes: &[Home], calls: &[crate::sim_call::Call]) -> Vec<String> {
    let mut out = Vec::new();
    for call in calls {
        let Some(o) = &call.called.machine else {
            continue;
        };
        for (h, f) in homes.iter().zip(&o.parks) {
            if let Home::Word(_) = h {
                out.push(app("=>", &[&call.called.ok, &eq(f, &machine::live())]));
            }
        }
    }
    out
}

impl Query<'_> {
    /// The claim on a block's own stop with code `code` and the state
    /// `snap` ([`bm::stops_as`], forward; in the backward form, backward);
    /// `at`, a statement's own stop: a stop in its code `[start, end)`
    /// only.
    pub(crate) fn stops_as(
        &self,
        s: &mut Script,
        stops: &[Stop],
        (code, snap): (&str, &Snap),
        at: Option<(u32, u32)>,
    ) -> Result<String, BackendError> {
        let dir = match self.mode {
            crate::sim_backend::Mode::Inverse => Dir::Backward,
            _ => Dir::Forward,
        };
        let how = (self.stubs.as_slice(), self.layout, dir);
        let mine: Vec<&Stop> = stops
            .iter()
            .filter(|t| at.is_none_or(|(a, b)| (a..b).contains(&t.m.next(dir))))
            .collect();
        bm::stops_as(s, &self.rel.homes, how, &mine, (code, snap), None)
    }

    /// Where the R-MIR run `ran` of a block of `p` goes, with flags and
    /// memory (module doc): each stop event in run order, then the code's
    /// end or the next block's entry (its own stop events first). `own`
    /// gives each body statement's code, `[start, end)`, where it has a
    /// span: a statement's stop is a stop there (#396; the stop
    /// discipline puts each of its stops, trap stubs included, in its
    /// span). The `Bool` that no earlier event stopped the run is named
    /// at each event, so the guards grow with the events, not their
    /// square.
    pub(crate) fn goes_machine(
        &mut self,
        w: &mut Words,
        p: &Proc,
        ran: &Ran,
        own: &[Option<(u32, u32)>],
    ) -> Result<Vec<(String, Goes)>, BackendError> {
        let mut out = Vec::new();
        let mut ok = "true".to_string();
        for (k, (c, code)) in ran.events.iter().enumerate() {
            let go = match ran.call_events.iter().position(|e| *e == k) {
                Some(j) => (ran.calls[j].assert.clone(), Goes::CalleeAssert(j)),
                None => {
                    let at = ran.stmts[k].and_then(|j| own.get(j).copied().flatten());
                    let stop = Goes::Stop(code.clone(), ran.before[k].clone(), at);
                    (c.clone(), stop)
                }
            };
            let first = |ok: &str, t: String| match ok {
                "true" => t,
                _ => and(&[ok.to_string(), t]),
            };
            out.push((first(&ok, go.0), go.1));
            ok = w.s.define("ok", Sort::Bool, &first(&ok, not(c)));
        }
        let tail = Snap {
            words: ran.words.clone(),
            parks: ran.parks.clone(),
            mem: ran.mem.clone(),
        };
        let next = |w: &mut Words, g: String, l, out: &mut Vec<(String, Goes)>| {
            let j = p
                .blocks
                .iter()
                .position(|b| b.head.labels().contains(&l))
                .ok_or_else(|| {
                    BackendError::Mismatch(format!("{}: L{} lands nowhere", p.name, l.0))
                })?;
            let head = &p.blocks[j].head;
            let evs = self
                .blocks
                .entry(w.s, &p.name, (head, &Via::Label(l)), &ran.words, &ran.parks)
                .map_err(BackendError::Rmir)?;
            let mut pass = vec![g];
            for (c, code) in evs {
                let mut h = pass.clone();
                h.push(c.clone());
                out.push((and(&h), Goes::Stop(code, tail.clone(), None)));
                pass.push(not(&c));
            }
            out.push((and(&pass), Goes::Reach(j, ran.words.clone())));
            Ok::<_, BackendError>(())
        };
        match &ran.exit {
            crate::rmir_block::Exit::End => out.push((ok, Goes::End(ran.words.clone()))),
            crate::rmir_block::Exit::Jump(l) => next(w, ok, *l, &mut out)?,
            crate::rmir_block::Exit::Fork { labels, first, .. } => {
                next(w, and(&[ok.clone(), first.clone()]), labels[0], &mut out)?;
                next(w, and(&[ok, not(first)]), labels[1], &mut out)?;
            }
        }
        Ok(out)
    }

    /// The premise of a segment whose R-MIR run goes as `goes`: with flags
    /// and memory (`events`, the block's stop events), it reaches a cut or
    /// the code's end without a stop, unless it must stop
    /// (`machine::must_stop`, or an access with `msize` 0; the query names
    /// it), when it stops with a park or horizon code (or `SMem`, with
    /// `msize` 0), or its block is `stuck` (no way out of it is one a run
    /// takes, [`crate::sim_range::stuck`]; the query names it), when it
    /// stops; of words alone, any place it goes.
    pub(crate) fn premise(
        &self,
        w: &mut Words,
        (tag, stuck): (&str, bool),
        goes: &[(String, Goes)],
        events: Option<&Vec<crate::machine::Event>>,
    ) -> Vec<String> {
        let Some(events) = events else {
            return goes.iter().map(|(g, _)| g.clone()).collect();
        };
        if stuck {
            w.s.comment(&format!("stops before the next block: {tag}"));
            let stops = goes.iter().filter(|(_, go)| matches!(go, Goes::Stop(..)));
            return stops.map(|(g, _)| g.clone()).collect();
        }
        // with msize 0 every access stops with `SMem`: a certain stop too
        let mem = Code::Mem.lit();
        let empty = self.msize == Some(0) && events.iter().any(|(_, k)| *k == mem);
        if machine::must_stop(events) || empty {
            w.s.comment(&format!("must stop: {tag}"));
            return goes
                .iter()
                .filter_map(|(g, go)| match go {
                    Goes::Stop(code, ..) => {
                        let mut how = vec![machine::stops_as_it_must(code)];
                        if empty {
                            how.push(eq(code, &mem));
                        }
                        Some(and(&[g.clone(), or(&how)]))
                    }
                    _ => None,
                })
                .collect();
        }
        goes.iter()
            .filter(|(_, go)| matches!(go, Goes::Reach(..) | Goes::End(..)))
            .map(|(g, _)| g.clone())
            .collect()
    }

    /// The claims on a cut's flags and memory: the merged machine `m`
    /// holds the R-MIR run's `parks` and memory `mem`.
    pub(crate) fn cut_state(
        &self,
        m: &crate::pisa_merge::Merged,
        parks: &[String],
        mem: &Option<String>,
    ) -> Vec<String> {
        let mut out = Vec::new();
        let mut want = vec![machine::live(); 32];
        for (h, f) in self.rel.homes.iter().zip(parks) {
            match h {
                Home::Reg(r) => want[r.index()] = f.clone(),
                Home::Word(_) => out.push(eq(f, &machine::live())),
            }
        }
        out.extend(m.park.iter().zip(&want).map(|(a, b)| eq(a, b)));
        out.extend(bm::memory(m, mem));
        out
    }
}
