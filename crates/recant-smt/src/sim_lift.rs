//! The `lift` certificate by simulation, loops included (crate README,
//! Simulation certificates): a lifted program against the LLVM function it
//! came from, with the relation the lifter states at each loop's top
//! (`recant_lift::relation`, [`Lifted::headers`]).
//!
//! The lifted `main` is `C; out_j ^= r_j; inv(C)`, cut at the copies into
//! its halves ([`crate::lift_split`]); a consuming one
//! (`recant_lift::consume`) is `C` alone, with no uncompute half.
//!
//! - **The compute half against LLVM.** The cut points of `C` are its
//!   `begin` and the top of each loop the lifter emitted (the block whose
//!   entry assertion is `k == 0` for the loop's counter `k`); those of the
//!   LLVM function are its entry and the loop blocks. From each cut point,
//!   with the store the lifter states there (each variable an LLVM value of
//!   the header, 0, the loop's counter, or any word) and those LLVM values
//!   free, the R-MIR segment ([`crate::rmir_segment::segment`]) and the LLVM
//!   segment ([`crate::llvm_walk::walk`]) run to the next cut point. The
//!   R-MIR run must not stop with `SAssert`; where it reaches a loop's top
//!   by its entry or its back label, LLVM reaches that loop's block by its
//!   entry or its back edge, and the store is the one the lifter states
//!   there; where it reaches `C`'s end, LLVM returns, and `out` holds the
//!   result unless it is poison.
//! - **The uncompute half against the compute half.** Every block of
//!   `inv(C)` undoes its mirror in `C` and the reverse
//!   ([`crate::sim_invert::mirrored`], with the cut's label map).
//!
//! **Unrolled loops.** The LLVM function is first unrolled by the checker
//! ([`crate::llvm_unroll::by`]) for each loop the lifter states it
//! unrolled ([`Lifted::unrolled`]); each segment claims that no run goes
//! past the last iteration (when every loop is unrolled, one claim on the
//! whole LLVM function says so instead, and a segment claims only that the
//! R-MIR run stops nowhere else). The lifter marks each unrolled iteration's
//! start with a one-iteration loop and states the relation there (a
//! header with an `iteration`); its LLVM cut block is the checker's own
//! copy of the header for that iteration, so the segments are one
//! iteration long.
//!
//! **The data memory (#368).** For a function with a run-time load
//! (`crate::llvm_mem`), every segment and block runs with the data memory
//! [`crate::llvm_mem::DATA`] of the checker's `msize` (R-MIR's machine
//! state: a segment may not stop at all, so no address reaches `msize`),
//! under its tables' and narrow arrays' premises; each segment claims that
//! no LLVM run reaches a run-time load out of its array (`oob`), and the
//! lifted program may exchange no word with the memory. With a run-time
//! store (#423), the memory is part of the relation at each cut instead
//! ([`crate::sim_lift_mem`]): one free memory at each loop's top, and at
//! each arrival there the claim that the R-MIR memory is the reading's.
//! The reading's memory has the poison of each word (#459): the claim at
//! an arrival and at the end waives the words LLVM leaves poison.
//!
//! **Preconditions**, each a named assertion: the LLVM function's
//! (`pre_*branch_*`, `pre_*assume_*`, `pre_*divide_*`, parameters in their
//! `range`), and
//! `pre_*count`: at a loop's top, the checker's count `n` of the
//! iterations done is at most 2^32 − 2, so each loop, each time it is
//! entered, runs at most 2^32 − 1 iterations. The counter is checked
//! against `n`: it is 0 by the entry, `n + 1` by the back edge (crate
//! README, Slice 4).

use crate::cert::{Certificate, Claim, LiftError, each_check};
use crate::lift_split::{split, whole};
use crate::llvm_bv::{V, value, within};
use crate::llvm_div_bound::Bounds;
use crate::llvm_ir::Func;
use crate::llvm_low64::Fact;
use crate::llvm_walk::walk;
use crate::rmir_segment;
use crate::sim_invert::{Mirror, mirrored};
use crate::sim_lift_bound::Bound;
use crate::sim_lift_erase::{ERASE_CLAIM, count_facts, end_words};
use crate::sim_lift_even::{EVEN_CLAIM, evens};
use crate::sim_lift_mem::{Data, LOADS_CLAIM, STORES_CLAIM};
use crate::sim_lift_relation::{CONST_CLAIM, facts, has_const, lefts, related, word32};
use crate::sim_lift_slice::{SLICE_CLAIM, slice, top_facts};
use crate::smtlib::{Script, Sort, and, app, eq, lit, not, or, zext};
use recant_lift::relation::{Header, Holds};
use recant_lift::{Contract, Lifted};
use recant_mir::ir::{BinOp, Expr, Label, Link, Proc};
use std::collections::{BTreeSet, HashMap, HashSet};

/// The claim of [`lift`].
macro_rules! lift_sim_claim {
    () => {
        "The lifted program, cut at its copy into the compute half C (the copy its last instruction) and the uncompute half U. From the lifter's start store (the LLVM parameters zero-extended, out and every ancilla 0) at C's begin, and at the top of every loop of C from the store the lifter states there (each variable an LLVM value of the loop's header, 0, the loop's counter, or any word, on the branches the path took) with those LLVM values free: the R-MIR run of C does not stop with SAssert, and it reaches the top of a loop by its entry (back) label with the store the lifter states there exactly when the LLVM run reaches that loop's block by its entry (back) edge, or C's end with each output variable the LLVM result word it is for unless that is poison (under the consuming contract, with no copy and no U, every other variable 0 too), when the LLVM run returns. Every block of U undoes its mirror in C, and the reverse. The LLVM run never goes past an unrolling the lifter states (the checker unrolls each such loop by the stated count), and it takes no guarded panic. On every input meeting the pre_ preconditions (no branch on poison, no false assume, no division by zero or poison, no guarded panic taken, parameters in range, each loop entered runs at most 2^32 - 1 iterations). The loop's counter is the checker's count of the iterations done: 0 by the entry, one more by the back edge."
    };
}

/// The `lift-sim` certificate of the lifted program `l` against the LLVM
/// function `f`.
#[doc = lift_sim_claim!()]
/// The premises, which must be `sat`, are the preconditions and that every
/// segment and every block can run. Each claim of a segment or a block is
/// checked alone ([`crate::cert`]'s `each_check`).
pub fn lift(f: &Func, l: &Lifted, name: &str) -> Result<Certificate, LiftError> {
    lift_with(f, l, name, crate::rmir_div::Chains::of(f, l).as_ref())
}

/// [`lift`], the chains of `div` run as their effect (none: every chain
/// runs as its code).
pub fn lift_with(
    f: &Func,
    l: &Lifted,
    name: &str,
    div: Option<&crate::rmir_div::Chains>,
) -> Result<Certificate, LiftError> {
    lift_under(f, l, name, (div, crate::sim_lift_div::bounds(f, l)))
}

/// Test entry point: [`lift_with`] stating the bounds `short` at loop
/// tops (`crate::sim_lift_div`).
#[doc(hidden)]
pub fn lift_under(
    f: &Func,
    l: &Lifted,
    name: &str,
    (div, short): (Option<&crate::rmir_div::Chains>, Option<Bounds>),
) -> Result<Certificate, LiftError> {
    let refused = |m: String| LiftError::Refused(format!("{name}: {m}"));
    if f.memory.as_ref().is_some_and(|m| m.written()) && l.contract == Contract::Consume {
        // with no uncompute half, nothing gives the memory back
        return Err(refused(
            "a store at a run-time index under the consuming contract".into(),
        ));
    }
    // the loops the lifter states it unrolled, unrolled by the checker
    let (read, unrolled) = (f, crate::llvm_unroll::by(f, &l.unrolled).map_err(refused)?);
    let f = &unrolled;
    crate::cert_lift::io_rule(f, &crate::cert_lift::Io::of(l), l.module.vars.len())
        .map_err(refused)?;
    let bounds = crate::llvm_slice::bounds(f).map_err(refused)?;
    // the claim excludes `SAssert` only: `SCheck` cannot happen on a
    // checked module (core law L3)
    l.checked()
        .map_err(|e| refused(format!("the lifted module is not well-formed: {e:?}")))?;
    let halves = match (l.contract, l.erased) {
        (Contract::Copy, false) => split(&l.module.main, &l.outputs),
        // a closed-form erase: one half, the whole contract at the end
        (Contract::Copy, true) => crate::sim_lift_erase::halves(f, l),
        (Contract::Consume, false) => whole(&l.module.main),
        (Contract::Consume, true) => Err("an erased program under the consuming contract".into()),
    }
    .map_err(refused)?;
    let mut s = Script::new();
    // the memory's part of the claim only where it is made: the comment is
    // part of the query text, so every other query stays as it was
    let indexed = f.memory.as_ref().filter(|m| m.indexed);
    let memory = match indexed {
        Some(m) if m.written() => STORES_CLAIM,
        Some(_) => LOADS_CLAIM,
        None => "",
    };
    let erase = if l.erased { ERASE_CLAIM } else { "" };
    s.comment(&format!(
        "recant-smt lift certificate (simulation): {name}\nclaim: {}{memory}{erase}\nthe first check-sat (the premises) must be sat, the second unsat",
        lift_sim_claim!()
    ));
    let mem = match indexed {
        Some(m) => Some(crate::sim_lift_mem::data(&mut s, f, l, m.msize).map_err(refused)?),
        None => None,
    };
    let mut q = Query {
        f,
        l,
        compute: &halves.compute,
        tops: Vec::new(),
        cuts: HashSet::new(),
        heads: BTreeSet::new(),
        bounded: false,
        whole_oob: false,
        bound_lemma: None,
        bounds,
        inputs: Vec::new(),
        pre: mem.as_ref().map(|d| d.pre.clone()).unwrap_or_default(),
        mem,
        runs: Vec::new(),
        claims: Vec::new(),
        div,
        short,
    };
    for h in &l.headers {
        crate::sim_lift_relation::counted(h).map_err(refused)?;
        let top = top(&halves.compute, h).ok_or_else(|| {
            refused(format!(
                "no loop top in the compute half counts with variable {}",
                h.counter
            ))
        })?;
        // an unrolled iteration's top is the checker's own copy of the
        // header for that iteration
        let at = match h.iteration {
            None => h.block.clone(),
            Some(j) => crate::llvm_unroll::label(&h.block, j),
        };
        let block = f
            .blocks
            .iter()
            .position(|b| b.label == at)
            .ok_or_else(|| refused(format!("no LLVM block %{at}")))?;
        q.cuts.extend(halves.compute.blocks[top].head.labels());
        q.heads.insert(block);
        q.tops.push((top, block, h));
    }
    if q.tops.iter().any(|(_, b, h)| !evens(f, *b, h).is_empty()) {
        s.comment(EVEN_CLAIM);
    }
    if q.tops.iter().any(|(_, b, h)| slice(f, *b, h).is_some()) {
        s.comment(SLICE_CLAIM);
    }
    if has_const(&l.headers) {
        s.comment(CONST_CLAIM);
    }
    if q.short.is_some() {
        s.comment(crate::sim_lift_div::DIV_CLAIM);
    }
    q.bound(&mut s, read)?;
    q.segment(&mut s, None)?;
    for j in 0..q.tops.len() {
        q.segment(&mut s, Some(j))?;
    }
    // with a run-time store, each block pair cut after each store
    // (`crate::lift_split::pieces`); no other query changes
    let cut = match q.mem.as_ref().is_some_and(Data::written) {
        true => crate::lift_split::pieces(&halves),
        false => None,
    };
    if let Some(inverse) = &halves.uncompute {
        let (forward, inverse, labels) = match &cut {
            Some((c, u, ls)) => (c, u, ls.clone()),
            None => (&halves.undone, inverse, halves.labels.clone()),
        };
        let mirror = Mirror {
            forward,
            inverse,
            labels,
            machine: q.mem.is_some(),
        };
        let m = mirrored(&mut s, &mirror, "m").map_err(|e| refused(e.to_string()))?;
        q.runs.extend(m.runs);
        q.claims.extend(m.claims);
        q.inputs.extend(m.inputs);
    }
    if !f.slices.is_empty() {
        q.pre.sort_by_key(|(n, _)| !n.contains("slice_"));
    }
    for (n, t) in &q.pre {
        s.assert_named(n, t);
    }
    let mut lemmas = crate::rmir_div::used(&mut s, div);
    lemmas.extend(q.bound_lemma.take());
    let mut premises = s.clone();
    premises.assert_named("every_segment_can_run", &and(&q.runs));
    if let Some(mut stepped) =
        crate::lift_store_steps::sim(f, l, name, (&premises, &s, &q.claims, &q.inputs))
    {
        stepped.lemmas.extend(lemmas);
        return Ok(stepped);
    }
    Ok(Certificate {
        lemmas,
        claim: Claim::LiftSim,
        name: name.to_string(),
        query: each_check(&premises, &s, &q.claims),
        inputs: q.inputs,
        refine: None,
    })
}

/// The block of `c` that is the top of the loop of `h`: its head is a loop
/// entry asserting `k == 0` of the counter's value.
fn top(c: &Proc, h: &Header) -> Option<usize> {
    let mut at = c.blocks.iter().enumerate().filter(|(_, b)| match &b.head {
        Link::Fork(f) => match (&f.cond, f.values.get(h.counter)) {
            (Expr::Bin(BinOp::Eq, x, z), Some(k)) => {
                **x == Expr::Val(*k)
                    && **z == Expr::Lit(0)
                    && f.region == recant_mir::ir::Region::Loop
            }
            _ => false,
        },
        _ => false,
    });
    match (at.next(), at.next()) {
        (Some((k, _)), None) => Some(k),
        _ => None,
    }
}

/// The query under construction.
struct Query<'q> {
    f: &'q Func,
    l: &'q Lifted,
    compute: &'q Proc,
    /// Each loop top: the compute half's block, the LLVM block, the
    /// relation.
    tops: Vec<(usize, usize, &'q Header)>,
    /// The loop tops' labels.
    cuts: HashSet<Label>,
    /// The LLVM loop blocks.
    heads: BTreeSet<usize>,
    /// The bound of the unrolled loops is one claim on the whole LLVM
    /// function (`bound`), not a claim of each segment.
    bounded: bool,
    /// That claim says no run reaches an access out of its array.
    whole_oob: bool,
    /// The bound as the summarized function's lemma (`crate::sim_lift_bound`).
    bound_lemma: Option<Certificate>,
    bounds: HashMap<String, Fact>,
    inputs: Vec<String>,
    pre: Vec<(String, String)>,
    /// The data memory of a function with a run-time load or store
    /// ([`crate::sim_lift_mem`]).
    mem: Option<Data>,
    runs: Vec<String>,
    claims: Vec<String>,
    /// The division chains run as their effect.
    div: Option<&'q crate::rmir_div::Chains>,
    /// The bounds stated at loop tops (`crate::sim_lift_div`).
    short: Option<Bounds>,
}

impl Query<'_> {
    fn declare(&mut self, s: &mut Script, name: String, sort: Sort) -> String {
        let n = s.declare(&name, sort);
        self.inputs.push(n.clone());
        n
    }

    /// The LLVM width of value `name` (a parameter, a phi, an instruction).
    fn width(&self, name: &str) -> Option<u32> {
        let f = self.f;
        let params = f.params.iter().map(|p| (&p.name, p.width));
        let phis = f
            .blocks
            .iter()
            .flat_map(|b| &b.phis)
            .map(|p| (&p.name, p.width));
        let insts = f
            .blocks
            .iter()
            .flat_map(|b| &b.insts)
            .filter_map(|i| i.name.as_ref().map(|n| (n, i.width)));
        params
            .chain(phis)
            .chain(insts)
            .find(|(n, _)| *n == name)
            .map(|(_, w)| w)
    }

    /// A parameter's value: free bits, never poison, in its range.
    fn param(&mut self, s: &mut Script, tag: &str, i: usize) -> Result<V, LiftError> {
        let p = &self.f.params[i];
        if !p.noundef {
            return Err(LiftError::Refused(format!(
                "parameter %{} is not noundef",
                p.name
            )));
        }
        let x = self.declare(s, format!("{tag}p{i}"), Sort::Bv(p.width));
        if let Some(sl) = self.f.slices.iter().find(|sl| sl.len == p.name) {
            self.pre.push((
                format!("pre_{tag}slice_p{i}"),
                app("bvule", &[&x, &lit(p.width, u64::from(sl.capacity))]),
            ));
        }
        if let Some(r) = p.range {
            self.pre
                .push((format!("pre_{tag}range_p{i}"), within(&x, p.width, r)));
        }
        Ok(value(&x, "false", p.width))
    }

    /// The bound of the unrolled loops as one claim
    /// ([`crate::sim_lift_bound`]): in the query on the whole function when
    /// it is acyclic, or the summarized function's lemma; with it, a
    /// segment need only show that the R-MIR run stops nowhere but where
    /// the LLVM run goes past the unrolling. Otherwise each segment claims
    /// the bound.
    fn bound(&mut self, s: &mut Script, read: &Func) -> Result<(), LiftError> {
        let b = crate::sim_lift_bound::of(s, read, self.f, self.l, self.mem.is_some())
            .map_err(LiftError::Refused)?;
        match b {
            Bound::Segments => return Ok(()),
            Bound::Whole(w) => {
                self.inputs.extend(w.inputs);
                self.pre.extend(w.pre);
                self.claims.extend(w.claims);
                self.whole_oob = w.oob;
            }
            Bound::Summary(c) => self.bound_lemma = Some(c),
        }
        self.bounded = true;
        Ok(())
    }

    /// The segment from the compute half's `begin` (`top` none) or from the
    /// top of loop `top`.
    fn segment(&mut self, s: &mut Script, top: Option<usize>) -> Result<(), LiftError> {
        let tag = top.map_or_else(|| "e_".to_string(), |j| format!("h{j}_"));
        let refused = |m: String| LiftError::Refused(format!("segment {tag}: {m}"));
        let vars = self.l.module.vars.len();
        let mut env: HashMap<String, V> = HashMap::new();
        let mut assumed = Vec::new();
        // the checker's own count of the iterations done, at a loop's top
        let mut ghost = None;
        let (block, start, first, words) = match top {
            None => {
                let mut words = Vec::new();
                for i in 0..self.f.params.len() {
                    let v = self.param(s, &tag, i)?;
                    words.push(word32(&v));
                    env.insert(self.f.params[i].name.clone(), v);
                }
                words.resize(vars, lit(32, 0));
                let begin = self
                    .compute
                    .blocks
                    .iter()
                    .position(|b| matches!(b.head, Link::Ends(_)))
                    .ok_or_else(|| refused("no begin block".to_string()))?;
                (0, begin, "true".to_string(), words)
            }
            Some(j) => {
                let (at, block, h) = self.tops[j];
                let names: BTreeSet<&String> = h
                    .holds
                    .iter()
                    .filter_map(|x| match x {
                        Holds::Value(n) | Holds::Left(n) => Some(n),
                        _ => None,
                    })
                    .chain(h.facts.iter().map(|(n, _)| n))
                    .collect();
                for (k, n) in names.into_iter().enumerate() {
                    let v = match self.f.params.iter().position(|p| &p.name == n) {
                        Some(i) => self.param(s, &tag, i)?,
                        None => {
                            let w = self
                                .width(n)
                                .ok_or_else(|| refused(format!("no LLVM value %{n}")))?;
                            let bits = self.declare(s, format!("{tag}v{k}"), Sort::Bv(w));
                            let poison = self.declare(s, format!("{tag}q{k}"), Sort::Bool);
                            if w == 64 {
                                // a low-word value is never at a loop top
                                // (`crate::llvm_low64`: no loop)
                                let Some(Fact::Below(m)) = self.bounds.get(n).copied() else {
                                    return Err(refused(format!("64-bit value %{n} has no bound")));
                                };
                                assumed.push(app("bvule", &[&bits, &lit(64, u64::from(m))]));
                            }
                            value(&bits, &poison, w)
                        }
                    };
                    env.insert(n.clone(), v);
                }
                let first = self.declare(s, format!("{tag}first"), Sort::Bool);
                let n = self.declare(s, format!("{tag}n"), Sort::Bv(32));
                let mut words = Vec::new();
                for (i, x) in h.holds.iter().enumerate() {
                    words.push(match x {
                        Holds::Value(n) => word32(&env[n]),
                        Holds::Zero => lit(32, 0),
                        Holds::Const(k) => lit(32, u64::from(*k)),
                        // the counter holds the iterations done
                        Holds::Count => n.clone(),
                        Holds::Any => self.declare(s, format!("{tag}w{i}"), Sort::Bv(32)),
                        // its countdown, once the counter's word is known
                        Holds::Left(_) => String::new(),
                    });
                }
                lefts(h, &mut words, &env);
                // entered by the loop's entry, no iteration is done; by its
                // back edge, at least one
                let zero = eq(&n, &lit(32, 0));
                assumed.push(app("=>", &[&first, &zero]));
                assumed.push(app("=>", &[&not(&first), &not(&zero)]));
                assumed.extend(facts(h, &env));
                // a phi even at the top, a slice loop's counter below its
                // length: claimed at every arrival below
                assumed.extend(top_facts(self.f, block, h, &env));
                assumed.extend(crate::sim_lift_div::facts(self.short.as_ref(), h, &env));
                if self.l.erased {
                    assumed.extend(count_facts(self.f, (block, h), &env, &n));
                }
                // the iteration this segment runs is at most the
                // (2^32 - 1)-th: its count after it is not 0 again
                self.pre.push((
                    format!("pre_{tag}count"),
                    app("bvule", &[&n, &lit(32, 0xffff_fffe)]),
                ));
                ghost = Some((at, n));
                (block, at, first, words)
            }
        };
        // the memory both runs start from: at the begin, R-MIR's is the
        // data memory and the reading's its own initial one, no word
        // poison (`Data::begin`); at a loop's top, with a run-time store,
        // one free memory, no word poison (`Data::top`)
        let (rmem, lmem) = match (&self.mem, top) {
            (Some(d), Some(_)) => {
                let (r, m, below) = d.top(s, &tag, &mut self.inputs);
                assumed.extend(below);
                (Some(r), m)
            }
            (Some(d), None) => (Some(d.mem.clone()), d.begin(self.f, &env).map_err(refused)?),
            (None, _) => (None, None),
        };
        let seg = rmir_segment::segment(
            s,
            &self.l.module,
            self.compute,
            (start, &first),
            (&words, rmem.as_ref()),
            (&self.cuts, self.div),
        )
        .map_err(|e| refused(e.to_string()))?;
        let llvm = walk(s, self.f, &tag, (block, env, lmem), &self.heads)
            .map_err(|e| refused(e.to_string()))?;
        self.pre.extend(llvm.pre);
        // no run goes past a loop unrolling the lifter states: by the one
        // claim on the whole function (then the R-MIR run may stop only
        // where the LLVM run goes past it), or by each segment
        let beyond = or(&llvm.beyond);
        let slice_bounded = self.whole_oob;
        let seg_oob = or(&llvm.oob);
        let mut claims = match (self.bounded, slice_bounded) {
            (true, true) => vec![or(&[beyond, seg_oob.clone(), not(&seg.stops)])],
            (true, false) => vec![or(&[beyond, not(&seg.stops)])],
            (false, _) => vec![not(&seg.stops), not(&beyond)],
        };
        // no run takes a guarded panic (`pre_*panic_*` excludes them), nor
        // reaches a run-time load out of its array (never assumed)
        claims.push(not(&or(&llvm.panics)));
        if self.mem.is_some() && !slice_bounded {
            claims.push(not(&seg_oob));
        }
        for (label, g, ws, rm) in &seg.arrivals {
            let Some((at, block, h)) = self
                .tops
                .iter()
                .find(|(t, _, _)| self.compute.blocks[*t].head.labels().contains(label))
            else {
                return Err(refused(format!("L{} is not a loop top", label.0)));
            };
            let back = self.compute.blocks[*at].head.labels().get(1) == Some(label);
            // the counter there: 0 by the entry; by the back edge, one more
            // iteration than at this segment's own top. Another loop's back
            // edge gets no count, so such an arrival is refuted: the lifter
            // emits loops of one block, so none is reached
            let count = match (back, &ghost) {
                (false, _) => Some(lit(32, 0)),
                (true, Some((t, n))) if t == at => Some(app("bvadd", &[n, &lit(32, 1)])),
                (true, _) => None,
            };
            let came: Vec<_> = llvm
                .arrivals
                .iter()
                .filter(|a| a.block == *block && a.back == back)
                .collect();
            claims.push(app(
                "=>",
                &[
                    g,
                    &or(&came.iter().map(|a| a.guard.clone()).collect::<Vec<_>>()),
                ],
            ));
            for a in came {
                let both = and(&[g.clone(), a.guard.clone()]);
                claims.push(app(
                    "=>",
                    &[
                        &both,
                        &related(h, ws, &a.env, count.as_deref(), &self.bounds),
                    ],
                ));
                let mut ev = top_facts(self.f, *block, h, &a.env);
                ev.extend(crate::sim_lift_div::facts(self.short.as_ref(), h, &a.env));
                if let (true, Some(n)) = (self.l.erased, &count) {
                    ev.extend(count_facts(self.f, (*block, h), &a.env, n));
                }
                if !ev.is_empty() {
                    claims.push(app("=>", &[&both, &and(&ev)]));
                }
                // the memory there is one the loop's segment starts from
                if let Some(m) = self
                    .mem
                    .as_ref()
                    .and_then(|d| d.related(rm.as_deref(), a.mem.as_ref()))
                {
                    claims.push(app("=>", &[&both, &m]));
                }
            }
        }
        if let Some((g, ws, _)) = &seg.end {
            let rets: Vec<String> = llvm.rets.iter().map(|(r, _, _)| r.clone()).collect();
            let kept = match self.l.erased {
                true => end_words(self.l, ws, &words),
                false => Vec::new(),
            };
            claims.push(app("=>", &[g, &or(&rets)]));
            // one claim per edge into the returning block: each is one way
            // of the branches before it, which the solver then decides alone
            for (r, vs, into) in &llvm.rets {
                let mut words: Vec<String> = self
                    .l
                    .outputs
                    .iter()
                    .zip(vs)
                    .map(|(o, v)| or(&[v.poison.clone(), eq(&ws[*o], &zext(32 - v.w, &v.bits))]))
                    .collect();
                if self.l.contract == Contract::Consume {
                    let rest = (0..ws.len()).filter(|i| !self.l.outputs.contains(i));
                    words.extend(rest.map(|i| eq(&ws[i], &lit(32, 0))));
                }
                words.extend(kept.iter().cloned());
                let split_words = self.mem.as_ref().is_some_and(Data::written);
                let ways = match into.is_empty() {
                    true => vec![r.clone()],
                    false => into.clone(),
                };
                for e in ways {
                    let at = and(&[g.clone(), r.clone(), e]);
                    match split_words {
                        true => claims.extend(words.iter().map(|w| app("=>", &[&at, w]))),
                        false => claims.push(app("=>", &[&at, &and(&words)])),
                    }
                }
            }
        }
        let assumed = and(&assumed);
        for (i, c) in claims.into_iter().enumerate() {
            // with the bound one claim, a run may stop (where the LLVM run
            // goes past the unrolling): the encoding's guards of the paths
            // after a stop are then no run, so the other claims are of the
            // runs that do not stop
            let c = match (self.bounded, slice_bounded, i) {
                (true, true, 1..) => app("=>", &[&and(&[not(&seg.stops), not(&seg_oob)]), &c]),
                (true, false, 1..) => app("=>", &[&not(&seg.stops), &c]),
                _ => c,
            };
            self.claims.push(app("=>", &[&assumed, &c]));
        }
        self.runs.push(assumed);
        Ok(())
    }
}
