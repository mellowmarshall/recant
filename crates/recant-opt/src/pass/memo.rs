//! Region synthesis memoization (with deterministic parallel precomputation)
//! and canonical sampled-equivalence memoization with exact `recant-meter`
//! accounting.

use super::{Candidate, Method, Place, rewrite_from_max};
use crate::gf2::Affine;
use crate::region::Region;
use crate::sample;
use crate::serial;
use crate::synth::{self, Step};
use crate::target_score::Strategy;
use crate::updates_memo::resolve_workers;
use recant_meter::Work;
use recant_mir::ir::{Expr, Instr, Module, UpdateOp, Value};
use std::borrow::Borrow;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicUsize, Ordering};

const PAR_SYNTH_THRESHOLD: usize = 4;

struct SynthCache {
    slots: Option<Vec<Step>>,
    pmh: Option<Vec<Step>>,
    serial: Vec<Vec<Step>>,
    aligned: bool,
}

trait SynthKey {
    fn as_parts(&self) -> (&Affine, &[u32]);
}

impl PartialEq for dyn SynthKey + '_ {
    fn eq(&self, other: &Self) -> bool {
        self.as_parts() == other.as_parts()
    }
}

impl Eq for dyn SynthKey + '_ {}

impl Hash for dyn SynthKey + '_ {
    fn hash<H: Hasher>(&self, state: &mut H) {
        let (m, z) = self.as_parts();
        m.hash(state);
        z.hash(state);
    }
}

#[derive(Clone)]
struct OwnedSynthKey(Affine, Vec<u32>);

impl SynthKey for OwnedSynthKey {
    fn as_parts(&self) -> (&Affine, &[u32]) {
        (&self.0, &self.1)
    }
}

impl PartialEq for OwnedSynthKey {
    fn eq(&self, other: &Self) -> bool {
        self.as_parts() == other.as_parts()
    }
}

impl Eq for OwnedSynthKey {}

impl Hash for OwnedSynthKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        let (m, z) = self.as_parts();
        m.hash(state);
        z.hash(state);
    }
}

impl<'a> Borrow<dyn SynthKey + 'a> for OwnedSynthKey {
    fn borrow(&self) -> &(dyn SynthKey + 'a) {
        self
    }
}

struct RefSynthKey<'a>(&'a Affine, &'a [u32]);

impl SynthKey for RefSynthKey<'_> {
    fn as_parts(&self) -> (&Affine, &[u32]) {
        (self.0, self.1)
    }
}

fn synthesize_key(map: &Affine, zero: &[u32], n: usize, strategy: Strategy) -> SynthCache {
    let est: synth::Estimate = &|step| strategy.estimate(step);
    let slots = synth::by_slots(map, n, est);
    let pmh = (n <= 64).then(|| synth::pmh(map, n)).flatten();
    let serial = serial::steps(map, zero, est);
    let aligned = synth::aligned(map, n);
    SynthCache {
        slots,
        pmh,
        serial,
        aligned,
    }
}

pub(super) struct SynthMemo<'a> {
    strategy: Strategy<'a>,
    entries: HashMap<OwnedSynthKey, SynthCache>,
}

impl<'a> SynthMemo<'a> {
    pub(super) fn new(strategy: Strategy<'a>) -> Self {
        Self {
            strategy,
            entries: HashMap::new(),
        }
    }

    pub(super) fn precompute_regions(&mut self, regions_by_place: &[(Place, Vec<Region>)]) {
        let mut seen: HashSet<OwnedSynthKey> = HashSet::new();
        let mut pending: Vec<(OwnedSynthKey, usize)> = Vec::new();
        for (_, regions) in regions_by_place {
            for r in regions.iter().rev() {
                let key = RefSynthKey(&r.map, &r.zero);
                if self.entries.contains_key(&key as &dyn SynthKey) {
                    continue;
                }
                let owned = OwnedSynthKey(r.map.clone(), r.zero.clone());
                if seen.insert(owned.clone()) {
                    pending.push((owned, r.slots.len()));
                }
            }
        }
        if pending.is_empty() {
            return;
        }
        let strategy = self.strategy;
        let workers = resolve_workers(pending.len(), PAR_SYNTH_THRESHOLD, strategy.workers);
        if workers <= 1 {
            for (key, n) in pending {
                let cache = synthesize_key(&key.0, &key.1, n, strategy);
                self.entries.insert(key, cache);
            }
            return;
        }
        let mut order: Vec<usize> = (0..pending.len()).collect();
        order.sort_unstable_by_key(|&i| std::cmp::Reverse(pending[i].1));
        let next = AtomicUsize::new(0);
        let run_worker = || {
            let mut local = Vec::new();
            loop {
                let pos = next.fetch_add(1, Ordering::Relaxed);
                let Some(&idx) = order.get(pos) else {
                    break;
                };
                let (key, n) = &pending[idx];
                local.push((idx, synthesize_key(&key.0, &key.1, *n, strategy)));
            }
            local
        };
        let chunks: Vec<Vec<(usize, SynthCache)>> = std::thread::scope(|s| {
            let mut handles = Vec::with_capacity(workers.saturating_sub(1));
            for _ in 1..workers {
                handles.push(s.spawn(recant_meter::carry(run_worker)));
            }
            let first = run_worker();
            let mut out = Vec::with_capacity(workers);
            out.push(first);
            for h in handles {
                out.push(h.join().expect("region synthesis worker panicked"));
            }
            out
        });
        let mut keys: Vec<Option<OwnedSynthKey>> =
            pending.into_iter().map(|(k, _)| Some(k)).collect();
        for chunk in chunks {
            for (idx, cache) in chunk {
                if let Some(key) = keys[idx].take() {
                    self.entries.insert(key, cache);
                }
            }
        }
    }

    pub(super) fn candidates_with_max(
        &mut self,
        m: &Module,
        place: Place,
        r: &Region,
        max_val: u32,
    ) -> (Vec<Candidate>, bool) {
        let key = RefSynthKey(&r.map, &r.zero);
        if !self.entries.contains_key(&key as &dyn SynthKey) {
            let cache = synthesize_key(&r.map, &r.zero, r.slots.len(), self.strategy);
            self.entries
                .insert(OwnedSynthKey(r.map.clone(), r.zero.clone()), cache);
        }
        let cached = &self.entries[&key as &dyn SynthKey];
        let mut out = Vec::new();
        if let Some(steps) = &cached.slots
            && let Some(c) = rewrite_from_max(m, place, r, Method::Slots, steps, max_val)
        {
            out.push(c);
        }
        if let Some(steps) = &cached.pmh
            && let Some(c) = rewrite_from_max(m, place, r, Method::Pmh, steps, max_val)
        {
            out.push(c);
        }
        for steps in &cached.serial {
            if let Some(c) = rewrite_from_max(m, place, r, Method::Serial, steps, max_val) {
                out.push(c);
            }
        }
        (out, cached.aligned)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum CanonInstr {
    Update {
        op: UpdateOp,
        dst: Value,
        src: Value,
        e: Expr,
    },
    Swap {
        dst: (Value, Value),
        src: (Value, Value),
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct AgreesKey {
    slots: usize,
    old: Vec<CanonInstr>,
    outputs: Vec<Value>,
    code: Vec<CanonInstr>,
    ends: Vec<Value>,
    zero: Vec<u32>,
}

fn rename_expr_checked(map: &HashMap<Value, Value>, e: &Expr) -> Option<Expr> {
    Some(match e {
        Expr::Lit(k) => Expr::Lit(*k),
        Expr::Val(v) => Expr::Val(*map.get(v)?),
        Expr::Bin(op, a, b) => Expr::Bin(
            *op,
            Box::new(rename_expr_checked(map, a)?),
            Box::new(rename_expr_checked(map, b)?),
        ),
        Expr::Not(a) => Expr::Not(Box::new(rename_expr_checked(map, a)?)),
        Expr::Shift(op, a, k) => Expr::Shift(*op, Box::new(rename_expr_checked(map, a)?), *k),
        Expr::Wide(lane, args) => {
            let mut out = Vec::with_capacity(4);
            for a in args.iter() {
                out.push(rename_expr_checked(map, a)?);
            }
            let arr: [Expr; 4] = out.try_into().ok()?;
            Expr::Wide(*lane, Box::new(arr))
        }
    })
}

fn canonicalize_seq(
    inputs: &[Value],
    body: &[Instr],
    ends: &[Value],
) -> Option<(Vec<CanonInstr>, Vec<Value>)> {
    let mut map: HashMap<Value, Value> = HashMap::with_capacity(inputs.len() + body.len() * 2);
    for (idx, &v) in inputs.iter().enumerate() {
        if map.insert(v, Value(idx as u32)).is_some() {
            return None;
        }
    }
    let mut next = u32::try_from(inputs.len()).ok()?;
    let mut alloc = |map: &mut HashMap<Value, Value>, v: Value| -> Option<Value> {
        let id = Value(next);
        next = next.checked_add(1)?;
        if map.insert(v, id).is_some() {
            return None;
        }
        Some(id)
    };
    let mut out = Vec::with_capacity(body.len());
    for ins in body {
        match ins {
            Instr::Update { op, dst, src, e } => {
                let c_src = *map.get(src)?;
                let c_e = rename_expr_checked(&map, e)?;
                let c_dst = alloc(&mut map, *dst)?;
                out.push(CanonInstr::Update {
                    op: *op,
                    dst: c_dst,
                    src: c_src,
                    e: c_e,
                });
            }
            Instr::Swap { dst, src } => {
                let c_s0 = *map.get(&src.0)?;
                let c_s1 = *map.get(&src.1)?;
                let c_d0 = alloc(&mut map, dst.0)?;
                let c_d1 = alloc(&mut map, dst.1)?;
                out.push(CanonInstr::Swap {
                    dst: (c_d0, c_d1),
                    src: (c_s0, c_s1),
                });
            }
            _ => return None,
        }
    }
    let c_ends: Option<Vec<Value>> = ends.iter().map(|v| map.get(v).copied()).collect();
    Some((out, c_ends?))
}

#[derive(Default)]
pub(super) struct AgreesMemo {
    entries: HashMap<AgreesKey, (bool, Work)>,
}

impl AgreesMemo {
    pub(super) fn agrees_under(
        &mut self,
        inputs: &[Value],
        outputs: &[Value],
        old: &[Instr],
        code: &[Instr],
        ends: &[Value],
        zero: &[u32],
    ) -> bool {
        let Some((c_old, c_out)) = canonicalize_seq(inputs, old, outputs) else {
            return sample::agrees_under(inputs, outputs, old, code, ends, zero);
        };
        let Some((c_code, c_ends)) = canonicalize_seq(inputs, code, ends) else {
            return sample::agrees_under(inputs, outputs, old, code, ends, zero);
        };
        let key = AgreesKey {
            slots: inputs.len(),
            old: c_old,
            outputs: c_out,
            code: c_code,
            ends: c_ends,
            zero: zero.to_vec(),
        };
        if let Some(&(ok, work)) = self.entries.get(&key) {
            recant_meter::charge_work(&work);
            return ok;
        }
        let (ok, work) =
            recant_meter::measure(|| sample::agrees_under(inputs, outputs, old, code, ends, zero));
        self.entries.insert(key, (ok, work));
        ok
    }
}
