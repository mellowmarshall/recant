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
//!   with that state ([`at_stop`]): each variable's word and flag in its
//!   register; a variable in the frame its word, and where the statement
//!   reads or writes it (it swaps the word out) its frame word, or that
//!   word 0 and the word in a pool register (no variable's home; the pool
//!   is assigned per statement); and the program's memory. `SFuel` never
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
use crate::smtlib::{Sort, and, app, eq, lit, not, or};
use recant_backend::regs::Home;
use recant_emu::isa::Reg;
use recant_mir::ir::{Dir, Link, Proc};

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

/// A `Bool`: the machine of stop `t` holds the state `snap` (module doc).
pub(crate) fn at_stop(homes: &[Home], t: &Stop, snap: &Snap) -> String {
    let mut out = Vec::new();
    for (i, h) in homes.iter().enumerate() {
        let (word, park) = (&snap.words[i], &snap.parks[i]);
        match h {
            Home::Reg(r) => {
                out.push(eq(&t.m.reg(r.bits()).term(), word));
                out.push(eq(&t.m.park[r.index()], park));
            }
            // a word the statement swaps out: in its frame word, or that
            // word 0 and the word in a pool register (no variable's home)
            Home::Word(a) if snap.touches.contains(&i) => {
                let at = t.m.word(*a).term();
                let pool: Vec<String> = (1..29u32)
                    .filter(|r| !homes.contains(&Home::Reg(Reg::from_bits(*r))))
                    .map(|r| eq(&t.m.reg(r).term(), word))
                    .collect();
                out.push(or(&[
                    eq(&at, word),
                    and(&[eq(&at, &lit(32, 0)), or(&pool)]),
                ]));
            }
            Home::Word(a) => out.push(eq(&t.m.word(*a).term(), word)),
        }
    }
    if let (Some(d), Some(a)) = (&t.m.data, &snap.mem) {
        out.push(eq(&d.array, a));
    }
    and(&out)
}

impl Query<'_> {
    /// The claim on a block's own stop with code `code` and the state
    /// `snap`: for each core stop, the PISA-T run stops at one of its traps
    /// with that state.
    pub(crate) fn stops_as(&self, stops: &[Stop], code: &str, snap: &Snap) -> String {
        let homes = &self.rel.homes;
        let each = Code::ALL.iter().filter_map(|c| {
            let holds: Vec<String> = stops
                .iter()
                .filter(|t| bm::matches(&self.stubs, self.cond, t, Dir::Forward, *c))
                .map(|t| and(&[t.guard.clone(), at_stop(homes, t, snap)]))
                .collect();
            match code.starts_with("(_ bv") {
                true if code != c.lit() => None,
                true => Some(or(&holds)),
                false => Some(app("=>", &[&eq(code, &c.lit()), &or(&holds)])),
            }
        });
        and(&each.collect::<Vec<_>>())
    }

    /// Where the R-MIR run `ran` of a block of `p` goes, with flags and
    /// memory (module doc): each stop event in run order, then the code's
    /// end or the next block's entry (its own stop events first).
    pub(crate) fn goes_machine(
        &mut self,
        w: &mut Words,
        p: &Proc,
        ran: &Ran,
    ) -> Result<Vec<(String, Goes)>, BackendError> {
        let mut out = Vec::new();
        let mut pass = Vec::new();
        for (k, (c, code)) in ran.events.iter().enumerate() {
            let go = match ran.call_events.iter().position(|e| *e == k) {
                Some(j) => (ran.calls[j].assert.clone(), Goes::CalleeAssert(j)),
                None => (c.clone(), Goes::Stop(code.clone(), ran.before[k].clone())),
            };
            let mut g = pass.clone();
            g.push(go.0);
            out.push((and(&g), go.1));
            pass.push(not(c));
        }
        let ok = and(&pass);
        let tail = Snap {
            words: ran.words.clone(),
            parks: ran.parks.clone(),
            mem: ran.mem.clone(),
            touches: Vec::new(),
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
            let mut snap = tail.clone();
            if let Link::Fork(f) = head {
                let vals = head.values();
                f.cond.each_value(&mut |v| {
                    snap.touches.extend(vals.iter().position(|x| *x == v));
                });
            }
            let mut pass = vec![g];
            for (c, code) in evs {
                let mut h = pass.clone();
                h.push(c.clone());
                out.push((and(&h), Goes::Stop(code, snap.clone())));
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
    /// `msize` 0); of words alone, any place it goes.
    pub(crate) fn premise(
        &self,
        w: &mut Words,
        tag: &str,
        goes: &[(String, Goes)],
        events: Option<&Vec<crate::machine::Event>>,
    ) -> Vec<String> {
        let Some(events) = events else {
            return goes.iter().map(|(g, _)| g.clone()).collect();
        };
        // with msize 0 every access stops with `SMem`: a certain stop too
        let mem = Code::Mem.lit();
        let empty = self.msize == Some(0) && events.iter().any(|(_, k)| *k == mem);
        if machine::must_stop(events) || empty {
            w.s.comment(&format!("must stop: {tag}"));
            return goes
                .iter()
                .filter_map(|(g, go)| match go {
                    Goes::Stop(code, _) => {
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
