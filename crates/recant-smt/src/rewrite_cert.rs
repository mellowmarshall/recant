//! The `rewrite` certificate (issue #150): a pass that rewrites code
//! inside blocks (`recant-opt`'s linear regions) keeps the meaning of
//! every block it changes.
//!
//! The two modules must have the same store, the same procedures and, in
//! each procedure, the same blocks with the same heads, the same tail
//! labels and the same calls (procedure and direction, in order); a block
//! may differ in its body and in the values its tail passes. For each
//! block that differs, from free words for its head's values (and, for a
//! conditional entry, a free label it is entered by) under which its
//! entry assertion holds:
//!
//! - each call of the rewritten block gets the same words as the same call
//!   of the first;
//! - it leaves by the same label (a conditional jump: the same choice);
//! - its tail passes the same words.
//!
//! **Calls** are not inlined. Call `k` of both blocks gets the same free
//! outcome (words, ends, stops). This is sound because a call's outcome is
//! a function of its words: the claim holds for every outcome, so for the
//! real one; with call `k`'s words equal (the claim, by induction on `k`),
//! both blocks' real outcomes of call `k` are the same. So the certificate
//! holds for loops and recursion: a block is straight-line code
//! (`crate::rmir_block`).
//!
//! The words and operators are `crate::rmir_word`'s, shared by every R-MIR
//! certificate and checked against the interpreter; none of it reads the
//! pass's linear reading.
//!
//! **A module that parks** (`park`, `wake`, `burn` anywhere in it) is read
//! with its park flags and data memory instead, forward and backward
//! (`crate::rewrite_cert_park`, #1049). A module with no flag keeps the
//! reading of words alone above, so its certificates are the same text as
//! before; a memory instruction in it is still not encoded.

use crate::cert::{Certificate, Claim, two_checks};
use crate::rewrite_cert_park as park;
use crate::rmir::EncodeError;
use crate::rmir_block::{Blocks, Called, Calls, Exit, Via};
use crate::rmir_state::Side;
use crate::smtlib::{Script, Sort, and, eq, not};
use recant_mir::ir::{Block, Dir, Instr, Link, Module, Proc};
use recant_mir::wf::{self, Checked, Kept};
use std::sync::Arc;

/// The outcome of call `k` is shared by both blocks; the words each block
/// gives each call are kept.
#[derive(Default)]
struct Shared {
    outcomes: Vec<Called>,
    args: Vec<Vec<String>>,
}

impl Calls for Shared {
    fn call(
        &mut self,
        s: &mut Script,
        _dir: Dir,
        _proc: usize,
        (args, _, _): (&[String], &[String], &Side),
    ) -> Result<Called, EncodeError> {
        let k = self.args.len();
        self.args.push(args.to_vec());
        if let Some(c) = self.outcomes.get(k) {
            return Ok(c.clone());
        }
        let c = Called {
            ok: s.declare(&format!("call{k}_ends"), Sort::Bool),
            assert: s.declare(&format!("call{k}_asserts"), Sort::Bool),
            results: (0..args.len())
                .map(|i| s.declare(&format!("call{k}_r{i}"), Sort::Bv(32)))
                .collect(),
            machine: None,
        };
        self.outcomes.push(c.clone());
        Ok(c)
    }
}

/// The calls of a block: procedure and direction, in order.
fn calls(b: &Block) -> Vec<(usize, Dir)> {
    b.body
        .iter()
        .filter_map(|i| match i {
            Instr::Call { proc, dir, .. } => Some((*proc, *dir)),
            _ => None,
        })
        .collect()
}

/// The labels and kind of a tail, without its values.
fn shape(
    l: &Link,
) -> (
    u8,
    Vec<recant_mir::ir::Label>,
    Option<recant_mir::ir::Region>,
) {
    match l {
        Link::Ends(_) => (0, Vec::new(), None),
        Link::Jump(t, _) => (1, vec![*t], None),
        Link::Fork(f) => (2, f.labels.to_vec(), Some(f.region)),
    }
}

fn emit_block_certs(
    p: &Proc,
    k: usize,
    (x, y): (&Block, &Block),
    (name, parks): (&str, bool),
    ensure_park: &mut dyn FnMut() -> Result<(), EncodeError>,
    out: &mut Vec<Certificate>,
) -> Result<(), EncodeError> {
    if x.head != y.head || shape(&x.tail) != shape(&y.tail) || calls(x) != calls(y) {
        return Err(EncodeError::Malformed {
            proc: p.name.clone(),
            msg: format!("the rewrite changed block {k}'s head, tail labels or calls"),
        });
    }
    let at = format!("{name} {} b{k}", p.name);
    let stops = park::can_assert(x) || park::can_assert(y);
    if parks || stops || park::has_mem(x) || park::has_mem(y) {
        ensure_park()?;
        out.extend(park::both(p, x, y, &at)?);
    } else {
        out.push(block(p, x, y, &at)?);
    }
    Ok(())
}

/// The rewrite certificates of `after` against `before`: one per block
/// that differs, named `<name> <procedure> b<k>`; refused when the two
/// differ in anything but blocks' bodies and tail values. When either
/// module parks, wakes or burns, two per block that differs (forward,
/// then `<name> <procedure> b<k> backward`), with park flags and memory
/// (`crate::rewrite_cert_park`), and refused unless the park-flag check
/// finds no fault in either module. A block whose update can stop with
/// `SAssert` (a 64-bit division lane) is read the same way, so its claim
/// holds the stops too.
pub fn rewrite(
    before: &Checked,
    after: &Checked,
    name: &str,
) -> Result<Vec<Certificate>, EncodeError> {
    let (a, b) = (before.module(), after.module());
    if a.vars != b.vars || a.procs.len() != b.procs.len() {
        return Err(EncodeError::Malformed {
            proc: a.main.name.clone(),
            msg: "the rewrite changed the store or the procedure table".to_string(),
        });
    }
    // a module that parks: the reading with flags and memory, both ways
    // (`crate::rewrite_cert_park`), once the park-flag check passes both
    let parks = park::parks(a) || park::parks(b);
    let mut park_checked = false;
    let mut ensure_park = || -> Result<(), EncodeError> {
        if !park_checked {
            park::checked(before, after)?;
            park_checked = true;
        }
        Ok(())
    };
    if parks {
        ensure_park()?;
    }
    let pairs = a.procs.iter().zip(&b.procs).chain([(&a.main, &b.main)]);
    let mut out = Vec::new();
    for (p, q) in pairs {
        if p.name != q.name || p.blocks.len() != q.blocks.len() {
            return Err(EncodeError::Malformed {
                proc: p.name.clone(),
                msg: "the rewrite changed a procedure's name or blocks".to_string(),
            });
        }
        for (k, (x, y)) in p.blocks.iter().zip(&q.blocks).enumerate() {
            if Arc::ptr_eq(x, y) || x == y {
                continue;
            }
            emit_block_certs(p, k, (x, y), (name, parks), &mut ensure_park, &mut out)?;
        }
    }
    Ok(out)
}

/// The certificate that block `y` equals block `x` of procedure `p`.
fn block(p: &Proc, x: &Block, y: &Block, name: &str) -> Result<Certificate, EncodeError> {
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt rewrite certificate: {name}\nclaim: from every entry that passes the block's entry assertion, the rewritten block makes each call with the words of the first, leaves by the same label and passes the same words\nthe first check-sat (the block can be entered) must be sat, the second unsat"
    ));
    let words: Vec<String> = (0..x.head.values().len())
        .map(|i| s.declare(&format!("h{i}"), Sort::Bv(32)))
        .collect();
    let mut inputs = words.clone();
    let via = match &x.head {
        Link::Ends(_) => Via::Begin,
        Link::Jump(l, _) => Via::Label(*l),
        Link::Fork(_) => {
            inputs.push(s.declare("first", Sort::Bool));
            Via::First("first".to_string())
        }
    };
    let mut blocks = Blocks::default();
    let enter = blocks.assertion(&mut s, &p.name, &x.head, &via, &words)?;
    s.assert_named("entered", &enter);
    let mut shared = Shared::default();
    let one = blocks.run(&mut s, &mut shared, &p.name, x, &words)?;
    let first_args = std::mem::take(&mut shared.args);
    let two = blocks.run(&mut s, &mut shared, &p.name, y, &words)?;
    let mut claims: Vec<String> = first_args
        .iter()
        .zip(&shared.args)
        .flat_map(|(u, v)| u.iter().zip(v).map(|(a, b)| eq(a, b)))
        .collect();
    claims.extend(one.words.iter().zip(&two.words).map(|(a, b)| eq(a, b)));
    match (&one.exit, &two.exit) {
        (Exit::Fork { first: f, .. }, Exit::Fork { first: g, .. }) => claims.push(eq(f, g)),
        (Exit::End, Exit::End) => {}
        (Exit::Jump(l), Exit::Jump(m)) if l == m => {}
        _ => {
            return Err(EncodeError::Malformed {
                proc: p.name.clone(),
                msg: format!("{name}: the two blocks leave differently"),
            });
        }
    }
    let premises = s.clone();
    s.assert_named("rewrite_differs", &not(&and(&claims)));
    Ok(Certificate {
        lemmas: Vec::new(),
        claim: Claim::Rewrite,
        name: name.to_string(),
        query: two_checks(&premises, &s),
        inputs,
        refine: None,
    })
}

pub use crate::rewrite_cert_park::ParkPath;

#[doc = "Why an incremental rewrite certification step could not produce certificates."]
#[derive(Clone, Debug)]
pub enum StepError {
    #[doc = "The baseline module is not well formed."]
    BeforeWf(Vec<wf::WfError>),
    #[doc = "The candidate module is not well formed."]
    AfterWf(Vec<wf::WfError>),
    #[doc = "Structural, park-flag, or certificate encoding refusal."]
    Encode(EncodeError),
}

#[doc = "Execution path metadata for an incremental rewrite step."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StepStats {
    #[doc = "Whether `before` matched the cached session baseline."]
    pub base_hit: bool,
    #[doc = "How `after` was checked for well-formedness."]
    pub wf_path: wf::Path,
    #[doc = "How park-flag verification ran."]
    pub park_path: ParkPath,
}

#[doc = "Pending incremental rewrite certification step; commit only after proving every certificate."]
pub struct Step {
    certs: Vec<Certificate>,
    stats: StepStats,
    generation: u64,
    next: Option<Base>,
}

impl Step {
    #[doc = "The certificates to prove for this rewrite."]
    pub fn certs(&self) -> &[Certificate] {
        &self.certs
    }

    #[doc = "Execution path metadata for this step."]
    pub fn stats(&self) -> StepStats {
        self.stats
    }
}

struct Base {
    module: Arc<Module>,
    kept: Kept,
    flags: park::FlagIndex,
    park: park::Cache,
}

impl Base {
    fn from_checked(module: Arc<Module>, kept: Kept) -> Self {
        let flags = park::FlagIndex::of(&module);
        Self {
            module,
            kept,
            flags,
            park: park::Cache::Unchecked,
        }
    }

    fn matches(&self, before: &Module) -> bool {
        let m = &*self.module;
        if m.vars != before.vars || m.procs.len() != before.procs.len() {
            return false;
        }
        m.procs
            .iter()
            .chain([&m.main])
            .zip(before.procs.iter().chain([&before.main]))
            .all(|(p, q)| {
                p.name == q.name
                    && p.borrowed == q.borrowed
                    && p.blocks.len() == q.blocks.len()
                    && p.blocks
                        .iter()
                        .zip(&q.blocks)
                        .all(|(x, y)| Arc::ptr_eq(x, y))
            })
    }
}

fn checked_self<'m>(kept: &Kept, module: &'m Module) -> Checked<'m> {
    kept.recheck(module, None)
        .0
        .expect("cached baseline is well formed")
}

fn proc_at(m: &Module, proc: Option<usize>) -> &Proc {
    match proc {
        Some(i) => &m.procs[i],
        None => &m.main,
    }
}

enum Diff {
    Same {
        all_ptr_eq: bool,
    },
    SingleProc {
        proc: Option<usize>,
        changed: Vec<usize>,
    },
    Fallback(wf::Whole),
}

fn classify_diff(before: &Module, after: &Module) -> Diff {
    if before.vars != after.vars {
        return Diff::Fallback(wf::Whole::Vars);
    }
    if before.procs.len() != after.procs.len() {
        return Diff::Fallback(wf::Whole::Procs);
    }
    let np = before.procs.len();
    let mut found: Option<(Option<usize>, Vec<usize>)> = None;
    let mut all_ptr_eq = true;
    for idx in 0..=np {
        let proc = (idx < np).then_some(idx);
        let (p, q) = (proc_at(before, proc), proc_at(after, proc));
        if p.name != q.name || p.borrowed != q.borrowed {
            return Diff::Fallback(wf::Whole::Others);
        }
        if p.blocks.len() != q.blocks.len() {
            return Diff::Fallback(wf::Whole::Blocks);
        }
        let mut changed = Vec::new();
        for (k, (x, y)) in p.blocks.iter().zip(&q.blocks).enumerate() {
            if !Arc::ptr_eq(x, y) {
                all_ptr_eq = false;
                if x != y {
                    changed.push(k);
                }
            }
        }
        if !changed.is_empty() {
            if found.is_some() {
                return Diff::Fallback(wf::Whole::Others);
            }
            found = Some((proc, changed));
        }
    }
    match found {
        None => Diff::Same { all_ptr_eq },
        Some((proc, changed)) => Diff::SingleProc { proc, changed },
    }
}

type Prepared = (Vec<Certificate>, wf::Path, ParkPath, Option<Base>);

#[doc = "Session-scoped incremental verifier for sequential rewrite candidates."]
#[derive(Default)]
pub struct Session {
    state: Option<Base>,
    generation: u64,
}

impl Session {
    #[doc = "Create an empty incremental rewrite certification session."]
    pub fn new() -> Self {
        Self::default()
    }

    #[doc = "Prepare rewrite certificates for `after` against `before` without advancing session state."]
    pub fn prepare(
        &mut self,
        before: &Module,
        after: &Module,
        name: &str,
    ) -> Result<Step, StepError> {
        let base_hit = self.state.as_ref().is_some_and(|b| b.matches(before));
        if !base_hit {
            let base_mod = Arc::new(before.clone());
            let checked = wf::check(&base_mod).map_err(StepError::BeforeWf)?;
            let kept = checked.kept();
            self.state = Some(Base::from_checked(base_mod, kept));
            self.generation = self.generation.wrapping_add(1);
        }
        let generation = self.generation;
        let base = self.state.as_mut().expect("session baseline initialized");
        let (certs, wf_path, park_path, next) = match classify_diff(&base.module, after) {
            Diff::Same { all_ptr_eq } => Self::prepare_same(base, after, all_ptr_eq)?,
            Diff::SingleProc { proc, changed } => {
                Self::prepare_single(base, after, name, proc, &changed)?
            }
            Diff::Fallback(why) => Self::prepare_fallback(base, after, name, why)?,
        };
        Ok(Step {
            certs,
            stats: StepStats {
                base_hit,
                wf_path,
                park_path,
            },
            generation,
            next,
        })
    }

    fn prepare_same(
        base: &mut Base,
        after: &Module,
        all_ptr_eq: bool,
    ) -> Result<Prepared, StepError> {
        let park_path = if base.flags.any() {
            let checked = checked_self(&base.kept, &base.module);
            base.park.verify_same(&checked).map_err(StepError::Encode)?
        } else {
            ParkPath::Skipped
        };
        let next = if all_ptr_eq {
            None
        } else {
            let after_mod = Arc::new(after.clone());
            let checked_after = base
                .kept
                .recheck(&after_mod, None)
                .0
                .expect("equal module is well formed");
            let next_kept = base.kept.next(&checked_after, Arc::clone(&after_mod));
            Some(Base {
                module: after_mod,
                kept: next_kept,
                flags: base.flags.clone(),
                park: base.park.clone(),
            })
        };
        Ok((Vec::new(), wf::Path::Local(0), park_path, next))
    }

    fn prepare_fallback(
        base: &Base,
        after: &Module,
        name: &str,
        why: wf::Whole,
    ) -> Result<Prepared, StepError> {
        let after_mod = Arc::new(after.clone());
        let checked_after = wf::check(&after_mod).map_err(StepError::AfterWf)?;
        let checked_before = checked_self(&base.kept, &base.module);
        let certs = rewrite(&checked_before, &checked_after, name).map_err(StepError::Encode)?;
        let park_path = if park::parks(&base.module)
            || park::parks(&after_mod)
            || certs.iter().any(|c| c.name.ends_with(" backward"))
        {
            ParkPath::Full
        } else {
            ParkPath::Skipped
        };
        let next_kept = checked_after.kept();
        drop(checked_after);
        let next = Base::from_checked(after_mod, next_kept);
        Ok((certs, wf::Path::Whole(why), park_path, Some(next)))
    }

    fn prepare_single(
        base: &mut Base,
        after: &Module,
        name: &str,
        proc: Option<usize>,
        changed: &[usize],
    ) -> Result<Prepared, StepError> {
        let after_mod = Arc::new(after.clone());
        let (checked_after, wf_path) = base.kept.recheck(&after_mod, proc);
        let checked_after = checked_after.map_err(StepError::AfterWf)?;
        let proc_idx = proc.unwrap_or(base.module.procs.len());
        let (p, q) = (proc_at(&base.module, proc), proc_at(&after_mod, proc));
        let changed_flags: Vec<bool> = changed
            .iter()
            .map(|&k| park::has_flag(&q.blocks[k]))
            .collect();
        let parks = base.flags.any() || changed_flags.iter().any(|&f| f);
        let calls_same = changed
            .iter()
            .all(|&k| calls(&p.blocks[k]) == calls(&q.blocks[k]));
        let mut park_path = ParkPath::Skipped;
        let mut next_park: Option<park::Base> = None;
        let (kept_ref, mod_ref, park_ref) = (&base.kept, &*base.module, &mut base.park);
        let mut ensure_park = || -> Result<(), EncodeError> {
            if next_park.is_some() {
                return Ok(());
            }
            let checked_before = checked_self(kept_ref, mod_ref);
            let (after_park, path) =
                park_ref.verify_pair(&checked_before, &checked_after, proc, calls_same)?;
            park_path = path;
            next_park = Some(after_park);
            Ok(())
        };
        if parks {
            ensure_park().map_err(StepError::Encode)?;
        }
        let mut certs = Vec::new();
        for &k in changed {
            emit_block_certs(
                p,
                k,
                (&p.blocks[k], &q.blocks[k]),
                (name, parks),
                &mut ensure_park,
                &mut certs,
            )
            .map_err(StepError::Encode)?;
        }
        let next_kept = kept_ref.next(&checked_after, Arc::clone(&after_mod));
        drop(checked_after);
        let next = Base {
            module: after_mod,
            kept: next_kept,
            flags: base.flags.updated(proc_idx, changed, &changed_flags),
            park: match next_park {
                Some(pb) => park::Cache::Clean(pb),
                None => park_ref.mark_dirty(proc, calls_same),
            },
        };
        Ok((certs, wf_path, park_path, Some(next)))
    }

    #[doc = "Advance the session baseline after every certificate in `step` has been proved."]
    pub fn commit(&mut self, step: Step) {
        if step.generation != self.generation {
            return;
        }
        if let Some(next) = step.next {
            self.state = Some(next);
            self.generation = self.generation.wrapping_add(1);
        }
    }
}
