//! The backend certificate by simulation, for every compiled program,
//! loops and recursion included (crate README, Simulation certificates).
//!
//! **The relation** comes from the backend's own data ([`Relation::of`]):
//! the variables' homes (`Compiled::layout`), and the asm labels of each
//! code of the program (`main`, `pI`, `pI_inv`): where each block's own
//! code starts (`recant_backend::Target::body`), the entry and exit, and
//! the call sites. The cut points are the block starts: a run of an R-MIR
//! block entered with words `w` is related to the machine at the block's
//! start with `w` in the homes, BR 0, every other register and data word 0
//! but r30, r31 and the stack, which hold what the code's entry left
//! there. Each segment is one block's body and tail and the head of the
//! block it goes to, on both sides.
//!
//! **Procedures, for every call depth.** A procedure's code is proved from
//! its entry `c + 1` with a free link `L` in r31 and a free stack base in
//! r30 (at least the frame, in memory; [`crate::pisa::Stack`]); its exit
//! `e` must hold the end words, r30 back at the base, every stack word
//! above it 0, and `(c - e) - L` in r31 (R-CALL). Each call site assumes
//! this of the callee ([`crate::sim_call`]), and checks the callee's entry
//! relation (the base: `main`'s `Layout::stack_start`, or the caller's
//! base plus `regs::LINK_WORDS`); so the claim holds at every depth, by induction over the
//! run.
//!
//! **What it claims of stops.** An R-MIR run that ends, or stops with
//! `SAssert`, does so with any fuel and budget large enough; so the R-MIR
//! side is the run without fuel or budget, and a segment whose R-MIR run
//! runs out (a callee that does not end) claims nothing. PISA-T has
//! neither. A run that fills the stack stops with `TMem` (the backend
//! README's one bound); the claim allows it only at an activation's own
//! link word, at most `regs::LINK_WORDS` above its base, or in a callee.
//! This is partial correctness: of a PISA-T run whose R-MIR run does not
//! end, nothing is claimed.

use crate::backend_cert::{BackendError, image};
use crate::cert::{Certificate, Claim, two_checks};
use crate::pisa::{self, Image, Stack, Why};
use crate::pisa_hook::Ends;
use crate::pisa_merge::{Merged, merged};
use crate::pisa_word::{Val, Words};
use crate::rmir::EncodeError;
use crate::rmir_block::{Blocks, Called, Calls, Exit, Via};
use crate::sim_call::{Call, Callee, Note, Segment};
use crate::sim_relation::{Frame, Relation};
use crate::smtlib::{Script, Sort, and, app, lit, not, or};
use recant_backend::regs::{DATA_WORDS, LINK_WORDS, link, stack};
use recant_backend::{Compiled, Target};
use recant_mir::ir::{Dir, Instr, Link, Proc};
use recant_mir::wf::Checked;
use std::collections::{BTreeMap, BTreeSet};

/// The claim of [`backend`].
macro_rules! backend_sim_claim {
    () => {
        "For every code of the program and every block b of its R-MIR: from the machine at b's start holding b's entry words in the variables' homes (BR 0, r30, r31 and the stack as the code's entry leaves them, every other register and data word 0), the PISA-T run reaches the start of the block the R-MIR run goes to, related to its words, or the code's end (main: HALT, clean, the end words in the homes; a procedure: its return SWAPBR with r30 back, the stack 0 and (c - e) - L in r31); it stops with TCome on a CBNZ on the condition register where the R-MIR run stops with SAssert; or it fills the stack (TMem at an activation's own link word, at most LINK_WORDS above its base, or in a callee). A procedure starts after its entry SWAPBR with any link L in r31 and any stack base at least the frame in r30; every call site meets the callee's entry relation (its base is main's stack start, or the caller's base plus LINK_WORDS) and assumes its exit relation."
    };
}

/// The `backend` simulation certificate of `p`, compiled from `main` of
/// `c`, with the relation the backend states ([`Relation::of`]).
#[doc = backend_sim_claim!()]
/// The premise, which must be `sat`, is that every segment's R-MIR run
/// can end or stop with `SAssert`.
pub fn backend(c: &Checked, p: &Compiled, name: &str) -> Result<Certificate, BackendError> {
    backend_with(p, &Relation::of(c.module(), p)?, name)
}

/// The certificate of [`backend`] with the relation `rel`.
pub fn backend_with(p: &Compiled, rel: &Relation, name: &str) -> Result<Certificate, BackendError> {
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt backend certificate (simulation): {name}\nclaim: {}\nthe first check-sat (every segment can run) must be sat, the second unsat",
        backend_sim_claim!()
    ));
    let mut q = Query {
        img: image(p)?,
        rel,
        frame: p.layout.frame(),
        start: p.layout.stack_start(),
        cond: p.layout.cond().bits(),
        callees: rel
            .codes
            .iter()
            .filter_map(|c| {
                let callee = Callee {
                    target: c.target,
                    back: c.back()?,
                    exit: c.exit,
                };
                Some((c.begin_start()?, callee))
            })
            .collect(),
        blocks: Blocks::default(),
        inputs: Vec::new(),
        facts: Vec::new(),
        runs: Vec::new(),
        claims: Vec::new(),
    };
    let mut w = Words::new(&mut s);
    for ci in 0..rel.codes.len() {
        q.code(&mut w, ci)?;
    }
    // the stack holds what the README says: DATA_WORDS words from main's
    // stack start to the end of the memory
    let capacity = q.img.mem.checked_sub(q.start as usize) == Some(DATA_WORDS);
    q.claims.push(capacity.to_string());
    let facts = and(&q.facts);
    let mut premises = w.s.clone();
    premises.assert_named("stack_bases", &facts);
    premises.assert_named("every_segment_can_run", &and(&q.runs));
    w.s.assert_named("stack_bases", &facts);
    w.s.assert_named("backend_differs", &not(&and(&q.claims)));
    Ok(Certificate {
        claim: Claim::BackendSim,
        name: name.to_string(),
        query: two_checks(&premises, &s),
        inputs: q.inputs,
    })
}

/// Where an R-MIR segment goes.
enum Goes {
    /// The start of this block with these words.
    Reach(usize, Vec<String>),
    /// The code's end with these words.
    End(Vec<String>),
    /// A false assertion at the next block's entry.
    Assert,
    /// Call `j` stops with `SAssert`.
    CalleeAssert(usize),
}

/// The query under construction.
struct Query<'r> {
    img: Image<'r>,
    rel: &'r Relation,
    frame: u32,
    /// `main`'s stack pointer at its calls (`Layout::stack_start`).
    start: u32,
    cond: u32,
    callees: BTreeMap<u32, Callee>,
    blocks: Blocks,
    inputs: Vec<String>,
    /// The stack bases' facts: at least the frame, in memory.
    facts: Vec<String>,
    /// For each segment: the `Bool` that its R-MIR run ends a segment.
    runs: Vec<String>,
    claims: Vec<String>,
}

impl Query<'_> {
    fn declare(&mut self, w: &mut Words, name: String, sort: Sort) -> String {
        let n = w.s.declare(&name, sort);
        self.inputs.push(n.clone());
        n
    }

    /// Every segment of code `ci`, the `begin` block's first.
    fn code(&mut self, w: &mut Words, ci: usize) -> Result<(), BackendError> {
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
        let blocks = &code.proc.blocks;
        let begin = blocks
            .iter()
            .position(|b| matches!(b.head, Link::Ends(_)))
            .ok_or_else(|| BackendError::Mismatch(format!("{}: no begin block", code.proc.name)))?;
        let mut body = None;
        let others = (0..blocks.len()).filter(|k| *k != begin);
        for k in [begin].into_iter().chain(others) {
            let start = match k == begin {
                true => entry.clone(),
                false => body.clone().ok_or_else(|| {
                    BackendError::Mismatch(format!(
                        "{}: no path from the entry reaches a block start",
                        code.proc.name
                    ))
                })?,
            };
            self.segment(w, ci, k, (&start, &entry), &mut body)?;
        }
        Ok(())
    }

    /// The segment of block `k` of code `ci` from the frame `start` (the
    /// code's entry frame is `entry`); the first segment sets the frame
    /// `body` every block start keeps.
    fn segment(
        &mut self,
        w: &mut Words,
        ci: usize,
        k: usize,
        (start, entry): (&Frame, &Frame),
        body: &mut Option<Frame>,
    ) -> Result<(), BackendError> {
        let code = &self.rel.codes[ci];
        let (p, blk) = (&code.proc, &code.proc.blocks[k]);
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
        let ran = self
            .blocks
            .run(w.s, &mut cut, &p.name, blk, &words)
            .map_err(BackendError::Rmir)?;
        self.inputs.append(&mut cut.inputs);
        let goes = self.goes(w, p, &ran.calls, &ran.exit, ran.words)?;
        // the PISA-T side
        let cuts: BTreeSet<u32> = code
            .starts
            .iter()
            .enumerate()
            .filter(|(j, _)| !matches!(p.blocks[*j].head, Link::Ends(_)))
            .map(|(_, at)| *at)
            .chain(code.entry.map(|_| code.exit))
            .collect();
        let n = blk
            .body
            .iter()
            .filter(|i| matches!(i, Instr::Call { .. }))
            .count();
        let at = code.starts[k];
        let mut hook = Segment {
            cuts: &cuts,
            callees: &self.callees,
            sites: code
                .sites
                .iter()
                .copied()
                .filter(|s| *s > at)
                .take(n)
                .collect(),
            calls: &cut.calls,
            homes: &self.rel.homes,
            frame: self.frame,
            start: self.start,
            mem: self.img.mem,
            notes: Vec::new(),
            obligations: Vec::new(),
        };
        let m = self.rel.machine(at, &words, start);
        let ends = pisa::run_hooked(
            w,
            self.img,
            Dir::Forward,
            vec![("true".to_string(), m)],
            &mut hook,
        )
        .map_err(BackendError::Pisa)?;
        if body.is_none() {
            *body = ends
                .cuts
                .iter()
                .find(|c| cuts.contains(&c.m.pc) && c.m.pc != code.exit)
                .map(|c| Frame {
                    sp: c.m.reg(stack().bits()),
                    link: c.m.reg(link().bits()),
                    stack: c.m.stack.clone(),
                });
        }
        // the claims
        let calls = p
            .blocks
            .iter()
            .any(|b| b.body.iter().any(|i| matches!(i, Instr::Call { .. })));
        let full = or(&self.full(&ends, &hook.notes, calls));
        let (mut runs, mut claims) = (Vec::new(), Vec::new());
        let begin = p
            .blocks
            .iter()
            .position(|b| matches!(b.head, Link::Ends(_)));
        let begin = begin == Some(k);
        for (g, go) in goes {
            let holds = match go {
                Goes::Reach(j, ws) => {
                    let arrived = self.arrived(w, &ends, code.starts[j]);
                    match (arrived, body.as_ref()) {
                        (Some(m), Some(f)) => self.rel.related(self.img.mem, &m, &ws, f),
                        _ => "false".to_string(),
                    }
                }
                Goes::End(ws) if code.entry.is_none() => {
                    let halt: Vec<_> = ends
                        .stops
                        .iter()
                        .filter(|t| t.why == Why::THalt && t.m.pc == code.exit && t.m.br == 0)
                        .collect();
                    match halt.is_empty() {
                        true => "false".to_string(),
                        false => {
                            let clean = Frame {
                                sp: Val::C(0),
                                link: Val::C(0),
                                stack: None,
                            };
                            self.rel
                                .related(self.img.mem, &merged(w, &halt), &ws, &clean)
                        }
                    }
                }
                Goes::End(ws) => {
                    match (self.arrived(w, &ends, code.exit), &entry.stack, &entry.link) {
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
                            self.rel.related(self.img.mem, &m, &ws, &exit)
                        }
                        _ => "false".to_string(),
                    }
                }
                Goes::Assert => or(&ends
                    .stops
                    .iter()
                    .filter(|t| t.why == Why::TCome && t.instr.name == "ICbnz")
                    .filter(|t| t.instr.field("s") == Ok(self.cond))
                    .map(|t| t.guard.clone())
                    .collect::<Vec<_>>()),
                Goes::CalleeAssert(j) => or(&ends
                    .notes
                    .iter()
                    .filter(|(_, n)| hook.notes[*n] == Note::Assert(j))
                    .map(|(g, _)| g.clone())
                    .collect::<Vec<_>>()),
            };
            claims.push(app("=>", &[&g, &or(&[full.clone(), holds])]));
            runs.push(g);
        }
        claims.extend(hook.obligations);
        // a block start's frame: its stack words are in the memory
        let assumed = match begin {
            true => "true".to_string(),
            false => start.in_memory(self.img.mem),
        };
        self.claims.push(app("=>", &[&assumed, &and(&claims)]));
        self.runs.push(and(&[assumed, or(&runs)]));
        Ok(())
    }

    /// Where the R-MIR run of a block goes, each under its guard (a call
    /// that runs out of fuel goes nowhere: no claim).
    fn goes(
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
            out.push((and(&[g, not(&a)]), Goes::Assert));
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
    fn arrived(&self, w: &mut Words, ends: &Ends, pc: u32) -> Option<Merged> {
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

/// The R-MIR calls of a block: free outcomes, kept for the call sites.
struct Cut {
    tag: String,
    calls: Vec<Call>,
    inputs: Vec<String>,
}

impl Calls for Cut {
    fn call(
        &mut self,
        s: &mut Script,
        dir: Dir,
        proc: usize,
        args: &[String],
    ) -> Result<Called, EncodeError> {
        let j = self.calls.len();
        let mut decl = |name: String, sort| {
            let d = s.declare(&name, sort);
            self.inputs.push(d.clone());
            d
        };
        let ok = decl(format!("{}_c{j}_ok", self.tag), Sort::Bool);
        let stops = decl(format!("{}_c{j}_assert", self.tag), Sort::Bool);
        let full = decl(format!("{}_c{j}_full", self.tag), Sort::Bool);
        let results = (0..args.len())
            .map(|i| decl(format!("{}_c{j}_r{i}", self.tag), Sort::Bv(32)))
            .collect();
        let called = Called {
            assert: and(&[not(&ok), stops]),
            ok,
            results,
        };
        self.calls.push(Call {
            target: Target::Proc(proc, dir),
            args: args.to_vec(),
            called: called.clone(),
            full,
        });
        Ok(called)
    }
}
