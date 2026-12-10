use super::types::Generator;
use crate::named_store::{At, Tree};
use recant_syntax::host_enums::{EnumInfo, PayloadSlot};
use recant_syntax::host_layout::{Field, Kind as Shape};

struct Instance {
    info: usize,
    tag: usize,
    payload: Vec<Option<usize>>,
}

pub(super) struct Role<'a> {
    pub(super) slot: usize,
    pub(super) kind: &'a PayloadSlot,
    pub(super) next: Option<usize>,
}

#[derive(Default)]
pub(super) struct Enums {
    infos: Vec<EnumInfo>,
    list: Vec<Instance>,
    owner: Vec<Option<usize>>,
}

impl Enums {
    pub(super) fn new(tree: &Tree<'_>, width: usize) -> Self {
        let mut out = Self {
            infos: tree.layout.enums.clone(),
            list: Vec::new(),
            owner: vec![None; width],
        };
        for field in &tree.layout.globals {
            out.field(tree, field, &At::default());
        }
        for (n, inst) in out.list.iter().enumerate() {
            for &s in inst.payload.iter().flatten() {
                out.owner[s] = Some(n);
            }
        }
        out
    }

    fn field(&mut self, tree: &Tree<'_>, field: &Field, parent: &At) {
        let at = parent.child(&field.name);
        match &field.kind {
            Shape::Record(r) => self.record(tree, r, at.into_record(None)),
            Shape::RecordArray(n, r) => {
                for row in 0..*n {
                    self.record(tree, r, at.clone().into_record(Some(row)));
                }
            }
            Shape::Word(_) | Shape::Array(..) | Shape::MultiArray(..) => {}
        }
    }

    fn record(&mut self, tree: &Tree<'_>, record: &str, at: At) {
        let width = self.owner.len();
        let Some(info) = self.infos.iter().position(|e| e.record == record) else {
            for f in tree.fields(record).unwrap_or_default() {
                self.field(tree, f, &at);
            }
            return;
        };
        let slot = |name: &str| {
            (tree.scalar(&at.child(name)).ok())
                .and_then(|s| s.first().copied())
                .filter(|&s| s < width)
        };
        let words = self.infos[info]
            .variant_payloads
            .first()
            .map_or(0, Vec::len);
        if let Some(tag) = slot("tag") {
            let payload = (0..words).map(|k| slot(&format!("p{k}"))).collect();
            self.list.push(Instance { info, tag, payload });
        }
    }

    fn active<'a>(
        &'a self,
        input: &[u32],
        info: &'a EnumInfo,
        tag: u32,
        slots: &[Option<usize>],
        fixed: &dyn Fn(usize) -> bool,
        out: &mut Vec<Role<'a>>,
    ) {
        let Some(variant) = info.variant_payloads.get(tag as usize) else {
            return;
        };
        let mut k = 0;
        while k < variant.len() {
            let at = |k: usize| slots.get(k).copied().flatten();
            if let Some(slot) = at(k) {
                out.push(Role {
                    slot,
                    kind: &variant[k],
                    next: at(k + 1),
                });
            }
            if let PayloadSlot::EnumTag {
                record,
                count,
                payload_words,
            } = &variant[k]
            {
                let nested = self.infos.iter().find(|e| &e.record == record);
                if let (Some(slot), Some(nested)) = (at(k), nested) {
                    let tag = match fixed(slot) {
                        true => input[slot],
                        false => input[slot] % (*count).max(1),
                    };
                    let end = (k + 1 + payload_words).min(slots.len());
                    let inner = slots.get(k + 1..end).unwrap_or_default();
                    self.active(input, nested, tag, inner, fixed, out);
                }
                k += payload_words;
            }
            k += 1;
        }
    }

    fn roles<'a>(
        &'a self,
        input: &[u32],
        inst: &Instance,
        fixed: &dyn Fn(usize) -> bool,
    ) -> Vec<Role<'a>> {
        let mut out = Vec::new();
        let info = &self.infos[inst.info];
        self.active(input, info, input[inst.tag], &inst.payload, fixed, &mut out);
        out
    }

    pub(super) fn role(
        &self,
        input: &[u32],
        i: usize,
        fixed: &dyn Fn(usize) -> bool,
    ) -> Option<Role<'_>> {
        let inst = &self.list[self.owner.get(i).copied().flatten()?];
        self.roles(input, inst, fixed)
            .into_iter()
            .find(|r| r.slot == i)
    }

    pub(super) fn shape(
        &self,
        input: &mut [u32],
        fixed: &dyn Fn(usize) -> bool,
        mut generate: Option<(&mut Generator, u64)>,
    ) {
        for inst in &self.list {
            for Role { slot, kind, next } in self.roles(input, inst, fixed) {
                if fixed(slot) {
                    continue;
                }
                let v = input[slot];
                input[slot] = match (kind, generate.as_mut()) {
                    (PayloadSlot::Unused, _) => 0,
                    (PayloadSlot::Bool, Some((g, a))) => g.pick(*a, &[0, 1], |g| g.next() & 1),
                    (PayloadSlot::Bool, None) => u32::from(v != 0),
                    (&PayloadSlot::Small { bits, signed }, Some((g, a))) => {
                        g.small(*a, bits, signed)
                    }
                    (&PayloadSlot::Small { bits, signed }, None) => fit(v, bits, signed),
                    (PayloadSlot::WideLow { .. }, Some((g, a))) => {
                        let w = g.wide(*a);
                        if let Some(hi) = next.filter(|&h| !fixed(h)) {
                            input[hi] = (w >> 32) as u32;
                        }
                        w as u32
                    }
                    (PayloadSlot::EnumTag { count, .. }, _) => v % (*count).max(1),
                    (PayloadSlot::Raw | PayloadSlot::WideHigh | PayloadSlot::WideLow { .. }, _) => {
                        v
                    }
                };
            }
        }
    }
}

fn fit(v: u32, bits: u32, signed: bool) -> u32 {
    let shift = 32 - bits;
    match signed {
        true => (((v << shift) as i32) >> shift) as u32,
        false => v & (u32::MAX >> shift),
    }
}
