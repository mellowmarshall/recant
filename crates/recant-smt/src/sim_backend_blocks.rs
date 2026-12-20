//! Per-block backend simulation certificates sharing one proved lemma set
//! ([`crate::sim_backend`]): splits large unrolled programs such as
//! `suite::arith::fix16_div` (835 blocks, 554 variables, 68 MB monolithic)
//! into one `two_checks` certificate per non-threaded block while keeping
//! full equivalence with `sim_backend::build`.

use crate::backend_cert::{BackendError, image};
use crate::backend_flow_park::Parks;
use crate::backend_machine::Traps;
use crate::cert::{Certificate, Claim, two_checks};
use crate::pisa_stack::Stack;
use crate::pisa_word::{Val, Words};
use crate::rmir_block::Blocks;
use crate::sim_backend::{BackStops, Fallbacks, Mode, Query, by_end, lemmas};
use crate::sim_call::Callee;
use crate::sim_relation::{Frame, Relation};
use crate::smtlib::{Script, Sort, and, app, lit, not};
use recant_backend::Compiled;
use recant_backend::regs::{DATA_WORDS, stack};
use recant_mir::ir::Link;
use recant_mir::wf::Checked;
use std::cell::Cell;
use std::collections::BTreeMap;

/// Shared lemmas (proved once) and independent per-block certificates
/// covering one compiled program in [`Mode::Forward`] or [`Mode::Backward`].
#[derive(Clone, Debug)]
pub struct BlockCerts {
    /// Rule, memory, transfer, halt, link `EXCH`, and flow lemmas relied on
    /// by every certificate in [`Self::blocks`].
    pub lemmas: Vec<Certificate>,
    /// One `two_checks` certificate per non-threaded block (plus an extra
    /// `rev_range` certificate per code when `sim_range::inverse::claims` is
    /// non-empty).
    pub blocks: Vec<Certificate>,
    /// Aggregate fallback counts across every encoded segment.
    pub fallbacks: Fallbacks,
}

/// Forward per-block backend simulation certificates for `p`, compiled from
/// `main` of `c` (equivalent to [`crate::sim_backend::backend`]).
pub fn backend_blocks(c: &Checked, p: &Compiled, name: &str) -> Result<BlockCerts, BackendError> {
    build_blocks(c, p, name, Mode::Forward)
}

/// Backward per-block backend simulation certificates for `p`, compiled from
/// `main` of `c` (equivalent to [`crate::sim_backend::backend_back`]).
pub fn backend_back_blocks(
    c: &Checked,
    p: &Compiled,
    name: &str,
) -> Result<BlockCerts, BackendError> {
    build_blocks(c, p, name, Mode::Backward)
}

fn finish_block(
    mut s: Script,
    claim: Claim,
    name: String,
    inputs: Vec<String>,
    facts: &[String],
    runs: &[String],
    claims: &[String],
) -> Certificate {
    let stack_facts = and(facts);
    let mut premises = s.clone();
    premises.assert_named("stack_bases", &stack_facts);
    premises.assert_named("every_segment_can_run", &and(runs));
    s.assert_named("stack_bases", &stack_facts);
    s.assert_named("backend_differs", &not(&and(claims)));
    Certificate {
        lemmas: Vec::new(),
        claim,
        name,
        query: two_checks(&premises, &s),
        inputs,
        refine: None,
    }
}

fn build_blocks(
    c: &Checked,
    p: &Compiled,
    name: &str,
    mode: Mode,
) -> Result<BlockCerts, BackendError> {
    let report = crate::backend_struct::check(c, p)
        .map_err(|e| BackendError::Mismatch(format!("structural check: {e}")))?;
    let rel = Relation::of(c.module(), p)?;
    let shared_lemmas = lemmas(c, p, &report, mode)?;
    let transfers = crate::sim_transfer::transfers(&report.flow_placed, rel.codes[0].exit)
        .map_err(BackendError::Mismatch)?;
    let parks = match p.uses_memory() {
        true => crate::backend_flow_park::parks(&report.flow_placed, p.layout.cond())
            .map_err(BackendError::Mismatch)?,
        false => Parks::default(),
    };
    let jumps = crate::sim_jumps::jumps(&report.flow_placed);
    let landings = crate::sim_jumps::landings(&report.flow_placed);
    let links = crate::sim_links::links(&report.flow_placed);
    let back_stops = BackStops::new();
    let ends = by_end(&report.spans)?;
    let img = image(p)?;
    let ranks = crate::pisa::topo_ranks(img.prog);
    let burns = crate::sim_back::burning(&rel);
    let burn_at = crate::backend_machine::burns(p);
    let callees: BTreeMap<u32, Callee> = rel
        .codes
        .iter()
        .filter_map(|code| {
            let callee = Callee {
                target: code.target,
                back: code.back()?,
                exit: code.exit,
                begin: code.begin_start()?,
            };
            Some((callee.begin, callee))
        })
        .collect();
    let frame = p.layout.stack_start();
    let claim = match mode {
        Mode::Backward => Claim::BackendBackSim,
        Mode::Forward | Mode::Inverse => Claim::BackendSim,
    };
    let msize = p.uses_memory().then(|| p.layout.msize());
    let mut blocks_out = Vec::new();
    let mut fell = Fallbacks::default();
    let mut checked_capacity = mode == Mode::Backward;

    for (ci, code) in rel.codes.iter().enumerate() {
        let code_blocks = &code.proc.blocks;
        let begin = code_blocks
            .iter()
            .position(|b| matches!(b.head, Link::Ends(_)))
            .ok_or_else(|| BackendError::Mismatch(format!("{}: no begin block", code.proc.name)))?;
        let others = (0..code_blocks.len()).filter(|k| *k != begin);
        let order: Vec<usize> = [begin]
            .into_iter()
            .chain(others)
            .filter(|k| !code.threaded.contains(k))
            .collect();
        let mut body: Option<Frame> = None;
        let mut prologue: Option<(Script, Vec<String>, Vec<String>, Frame)> = None;

        for k in order {
            let is_begin = k == begin;
            let (mut s, init_inputs, base_facts) = match (is_begin, &prologue) {
                (true, _) | (_, None) => (Script::new(), Vec::new(), Vec::new()),
                (false, Some((ps, pi, pf, _))) => (ps.clone(), pi.clone(), pf.clone()),
            };
            let mut q = Query {
                mode,
                compiled: p,
                img,
                ranks: ranks.clone(),
                rel: &rel,
                frame,
                start: frame,
                msize,
                traps: Traps::of(p),
                burns: burns.clone(),
                burn_at: burn_at.clone(),
                layout: p.layout,
                callees: callees.clone(),
                blocks: Blocks::default(),
                inverse: &[],
                spans: &report.spans,
                ends: ends.clone(),
                jumps: &jumps,
                landings: &landings,
                back_stops: &back_stops,
                parks: &parks,
                links: &links,
                transfers: &transfers,
                inputs: init_inputs,
                facts: base_facts,
                runs: Vec::new(),
                claims: Vec::new(),
                fell_back: Cell::new(Fallbacks::default()),
            };
            let mut w = Words::new(&mut s);
            let entry = match (is_begin, code.entry, &prologue) {
                (true, Some(_), _) => {
                    let base = q.declare(&mut w, format!("c{ci}_base"), Sort::Bv(32));
                    let l = q.declare(&mut w, format!("c{ci}_link"), Sort::Bv(32));
                    q.facts
                        .push(app("bvule", &[&lit(32, u64::from(frame)), &base]));
                    q.facts
                        .push(app("bvult", &[&base, &lit(32, img.mem as u64)]));
                    Frame {
                        sp: Val::C(0),
                        link: Val::T(l),
                        stack: Some(Stack {
                            reg: stack().bits(),
                            base,
                            frame,
                            words: BTreeMap::new(),
                        }),
                    }
                }
                (false, Some(_), Some((_, _, _, e))) => e.clone(),
                _ => Frame {
                    sp: Val::C(0),
                    link: Val::C(0),
                    stack: None,
                },
            };
            let start = match (is_begin, &body) {
                (true, _) => entry.clone(),
                (false, Some(f)) => f.clone(),
                (false, None) => {
                    return Err(BackendError::Mismatch(format!(
                        "{}: no path from the entry reaches a block start",
                        code.proc.name
                    )));
                }
            };
            q.segment(&mut w, ci, k, (&start, &entry), &mut body)?;
            if !checked_capacity {
                let capacity = img.mem.checked_sub(frame as usize) == Some(DATA_WORDS);
                q.claims.push(capacity.to_string());
                checked_capacity = true;
            }
            drop(w);
            if is_begin && code.entry.is_some() {
                prologue = Some((s.clone(), q.inputs.clone(), q.facts.clone(), entry));
            }
            let fb = q.fell_back.get();
            fell = fell.with(&[
                fb.spans,
                fb.paths,
                fb.links,
                fb.transfers,
                fb.exchs,
                fb.taken,
                fb.guarded,
                fb.stopped,
            ]);
            blocks_out.push(finish_block(
                s,
                claim,
                format!("{name} c{ci}_b{k}"),
                q.inputs,
                &q.facts,
                &q.runs,
                &q.claims,
            ));
        }

        let mut s_inv = Script::new();
        let mut inv_claims = Vec::new();
        crate::sim_range::inverse::claims(&mut s_inv, &mut inv_claims, code, p)?;
        if !inv_claims.is_empty() {
            let mut premises = s_inv.clone();
            premises.assert_named("stack_bases", "true");
            premises.assert_named("every_segment_can_run", "true");
            s_inv.assert_named("stack_bases", "true");
            s_inv.assert_named("backend_differs", &not(&and(&inv_claims)));
            blocks_out.push(Certificate {
                lemmas: Vec::new(),
                claim,
                name: format!("{name} c{ci}_rev_range"),
                query: two_checks(&premises, &s_inv),
                inputs: Vec::new(),
                refine: None,
            });
        }
    }

    Ok(BlockCerts {
        lemmas: shared_lemmas,
        blocks: blocks_out,
        fallbacks: fell,
    })
}
