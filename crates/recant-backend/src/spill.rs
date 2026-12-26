#![doc = "Register assignment for straight-line code, with reversible spilling."]

use crate::Error;
use crate::op::Op;
use crate::regs::{Home, Layout};
pub(crate) use crate::spill_run::{
    AssignedStretch, SmallWrites, StretchOps, StretchStmt, run_stretch,
};
use recant_emu::isa::Reg;
use std::collections::BTreeMap;

#[doc = "A register as selection names it."]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum V {
    #[doc = "r0, which reads 0."]
    Zero,
    #[doc = "The home of store variable `i` (0-based)."]
    Var(usize),
    #[doc = "The condition register."]
    Cond,
    #[doc = "The temporary at depth `j` of selection's stack."]
    Temp(u32),
}

#[doc = "Assigned code: the operations, and the temporary slots it uses."]
#[derive(Debug)]
pub struct Assigned {
    #[doc = "The operations on PISA-T registers."]
    pub ops: Vec<Op>,
    #[doc = "The temporary slots used (slots 0..`slots`)."]
    pub slots: u32,
}

pub(crate) fn fixed(l: Layout, v: V) -> Option<Reg> {
    match v {
        V::Zero => Some(Reg::ZERO),
        V::Cond => (!l.is_scratch()).then(|| l.cond()),
        V::Var(i) => match l.home(i) {
            Home::Reg(r) => Some(r),
            Home::Word(_) => None,
        },
        V::Temp(_) => None,
    }
}

fn direct(l: Layout, v: V) -> Option<Reg> {
    match v {
        V::Temp(j) => (j < l.temp_regs()).then(|| Reg::from_bits(l.first_temp() + j)),
        _ => fixed(l, v),
    }
}

#[doc = "Give every register of `code` a PISA-T register."]
pub fn assign(code: &[Op<V>], l: Layout) -> Result<Assigned, Error> {
    let fits = code
        .iter()
        .all(|o| o.regs_small().iter().all(|v| direct(l, *v).is_some()));
    if fits {
        let ops = code
            .iter()
            .map(|o| o.map(|v| direct(l, v).unwrap_or(Reg::ZERO)))
            .collect();
        return Ok(Assigned { ops, slots: 0 });
    }
    if !l.is_spilled() {
        let mut need = 0u32;
        for o in code {
            for &v in o.regs_small().iter() {
                if let V::Temp(j) = v {
                    need = need.max(j.saturating_add(1));
                }
            }
        }
        return Err(Error::TooManyTemporaries {
            vars: l.vars(),
            need,
        });
    }
    let compacted = compact_sparse_temps(code);
    Ok(crate::spill_run::run_single(
        compacted.as_deref().unwrap_or(code),
        l,
    ))
}

fn compact_sparse_temps(code: &[Op<V>]) -> Option<Vec<Op<V>>> {
    let limit = code.len().saturating_mul(4).min(u32::MAX as usize);
    let sparse = code.iter().any(|o| {
        o.regs_small()
            .iter()
            .any(|&v| matches!(v, V::Temp(t) if (t as usize) >= limit))
    });
    if !sparse {
        return None;
    }
    let mut map: BTreeMap<u32, u32> = BTreeMap::new();
    for o in code {
        for &v in o.regs_small().iter() {
            if let V::Temp(t) = v {
                let next = map.len() as u32;
                map.entry(t).or_insert(next);
            }
        }
    }
    Some(
        code.iter()
            .map(|o| {
                o.map(|v| match v {
                    V::Temp(t) => map.get(&t).copied().map_or(V::Zero, V::Temp),
                    other => other,
                })
            })
            .collect(),
    )
}

pub(crate) fn assign_stretch(stmts: &[StretchStmt], l: Layout, zero: &[usize]) -> AssignedStretch {
    run_stretch(stmts, l, zero)
}
