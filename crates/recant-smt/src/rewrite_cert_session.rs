//! Session-scoped incremental verifier for sequential rewrite candidates
//! (issue #1926), extracted from `crate::rewrite_cert`.

use crate::cert::Certificate;
use crate::rewrite_cert::{calls, emit_block_certs, rewrite};
use crate::rewrite_cert_park as park;
use crate::rewrite_cert_park_cache::{self as park_cache, ParkPath};
use crate::rmir::EncodeError;
use recant_mir::ir::{Module, Proc};
use recant_mir::wf::{self, Checked, Kept};
use std::sync::Arc;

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
    flags: park_cache::FlagIndex,
    park: park_cache::Cache,
}

impl Base {
    fn from_checked(module: Arc<Module>, kept: Kept) -> Self {
        let flags = park_cache::FlagIndex::of(&module);
        Self {
            module,
            kept,
            flags,
            park: park_cache::Cache::Unchecked,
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
        let mut next_park: Option<park_cache::Base> = None;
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
                Some(pb) => park_cache::Cache::Clean(pb),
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
