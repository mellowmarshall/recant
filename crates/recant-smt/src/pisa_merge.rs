//! The machine of a set of stopped PISA-T paths, as terms: what the
//! certificates compare with the R-MIR side.

use crate::pisa::Stop;
use crate::pisa_word::{Cond, Val, Words};
use crate::smtlib::or;
use std::collections::BTreeMap;

/// The machine of a set of stopped paths, as terms: each word is the one of
/// the path whose guard holds (they exclude each other), the last path's
/// where none does.
#[derive(Clone, Debug)]
pub struct Merged {
    /// The `Bool` that one of the paths is taken.
    pub any: String,
    /// The PC.
    pub pc: String,
    /// BR.
    pub br: String,
    /// The reason, as its [`crate::pisa::Why::code`] in 8 bits.
    pub why: String,
    /// r0..r31.
    pub regs: Vec<String>,
    /// Every data word any path changed, by address.
    pub mem: BTreeMap<u32, String>,
    /// Every word above a free stack base that any path changed, by offset
    /// ([`crate::pisa_stack::Stack`]).
    pub stack: BTreeMap<u32, String>,
    /// The park flag of each register.
    pub park: Vec<String>,
    /// The program's data memory's array, when the paths have one.
    pub data: Option<String>,
}

/// Merge `stops` (at least one) into one machine.
pub fn merged(w: &mut Words, stops: &[&Stop]) -> Merged {
    let pick = |w: &mut Words, f: &dyn Fn(&Stop) -> Val| {
        let mut it = stops.iter().rev();
        let mut acc = it.next().map_or(Val::C(0), |s| f(s));
        for s in it {
            acc = w.merge(&s.guard, &f(s), &acc);
        }
        acc.term()
    };
    let byte = |v: u32| crate::smtlib::lit(8, u64::from(v));
    let mut why = stops.last().map_or(byte(0), |s| byte(s.why.code()));
    for s in stops.iter().rev().skip(1) {
        why = crate::smtlib::ite(&s.guard, &byte(s.why.code()), &why);
    }
    let regs = (0..32u32)
        .map(|r| pick(w, &|s: &Stop| s.m.reg(r)))
        .collect();
    let keys: Vec<u32> = stops.iter().flat_map(|s| s.m.mem.keys().copied()).collect();
    let mem = keys
        .into_iter()
        .map(|k| (k, pick(w, &|s: &Stop| s.m.word(k))))
        .collect();
    let above = |s: &Stop, k: u32| {
        let words = s.m.stack.as_ref().map(|t| &t.words);
        words.and_then(|t| t.get(&k).cloned()).unwrap_or(Val::C(0))
    };
    let keys: Vec<u32> = stops
        .iter()
        .flat_map(|s| s.m.stack.iter().flat_map(|t| t.words.keys().copied()))
        .collect();
    let stack = keys
        .into_iter()
        .map(|k| (k, pick(w, &|s: &Stop| above(s, k))))
        .collect();
    let park = (0..32)
        .map(|r| {
            let mut it = stops.iter().rev();
            let mut acc = it
                .next()
                .map_or_else(crate::machine::live, |s| s.m.park[r].clone());
            for s in it {
                if s.m.park[r] != acc {
                    acc = crate::smtlib::ite(&s.guard, &s.m.park[r], &acc);
                }
            }
            acc
        })
        .collect();
    let mut it = stops
        .iter()
        .rev()
        .filter_map(|s| Some((&s.guard, &s.m.data.as_ref()?.array)));
    let mut data = it.next().map(|(_, a)| a.clone());
    for (g, a) in it {
        if data.as_ref() != Some(a) {
            let t = crate::smtlib::ite(g, a, data.as_deref().unwrap_or(a));
            data = Some(w.s.define("dm", crate::smtlib::Sort::Mem, &t));
        }
    }
    Merged {
        park,
        data,
        any: w
            .guard(&Cond::S(or(&stops
                .iter()
                .map(|s| s.guard.clone())
                .collect::<Vec<_>>())))
            .term(),
        pc: pick(w, &|s: &Stop| Val::C(s.m.pc)),
        br: pick(w, &|s: &Stop| Val::C(s.m.br)),
        why,
        regs,
        mem,
        stack,
    }
}
