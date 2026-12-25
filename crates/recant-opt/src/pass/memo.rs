use super::{Candidate, Method, Place, rewrite};
use crate::cost;
use crate::gf2::Affine;
use crate::region::Region;
use crate::serial;
use crate::synth::{self, Step};
use recant_mir::ir::Module;
use std::borrow::Borrow;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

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

#[derive(Default)]
pub(super) struct SynthMemo {
    entries: HashMap<OwnedSynthKey, SynthCache>,
}

impl SynthMemo {
    pub(super) fn candidates(
        &mut self,
        m: &Module,
        place: Place,
        r: &Region,
    ) -> (Vec<Candidate>, bool) {
        let key = RefSynthKey(&r.map, &r.zero);
        if !self.entries.contains_key(&key as &dyn SynthKey) {
            let n = r.slots.len();
            let est: synth::Estimate = &cost::estimate;
            let slots = synth::by_slots(&r.map, n, est);
            let pmh = (n <= 64).then(|| synth::pmh(&r.map, n)).flatten();
            let serial = serial::steps(&r.map, &r.zero, est);
            let aligned = synth::aligned(&r.map, n);
            self.entries.insert(
                OwnedSynthKey(r.map.clone(), r.zero.clone()),
                SynthCache {
                    slots,
                    pmh,
                    serial,
                    aligned,
                },
            );
        }
        let cached = &self.entries[&key as &dyn SynthKey];
        let mut out = Vec::new();
        if let Some(steps) = &cached.slots
            && let Some(c) = rewrite(m, place, r, Method::Slots, steps)
        {
            out.push(c);
        }
        if let Some(steps) = &cached.pmh
            && let Some(c) = rewrite(m, place, r, Method::Pmh, steps)
        {
            out.push(c);
        }
        for steps in &cached.serial {
            if let Some(c) = rewrite(m, place, r, Method::Serial, steps) {
                out.push(c);
            }
        }
        (out, cached.aligned)
    }
}
