//! Two-word `i64` values (#496) in the checker's independent LLVM reading.
//!
//! Shares no code with `recant_lift::two64`. Without slice capacities, when
//! the 32-bit reading and the low-word reading (`crate::llvm_low64`) both
//! refuse a function, the function is read at 64 bits and each `i64` value
//! `%v` becomes two 32-bit words, `%v.lo` (bits 0 to 31) and `%v.hi` (bits
//! 32 to 63). The values of the form: an `i64 noundef` parameter (the two
//! parameters `%v.lo`, `%v.hi`), and `sext i32 a to i64`, `zext i32 a to
//! i64` (#1229), `add i64 a, b`, `sub i64 a, b` (#536: RV32IM's `srem
//! i64` is `sdiv`, `mul` and `sub`), `mul i64 a, b`, `or i64 a, b` (#1011), `ashr i64 a, k` (a constant `k` from 1 to 31, or 63),
//! `sdiv i64 a, 2^k` (`k` from 1 to 31), `sdiv` and `srem i64 a, d` (#498:
//! a constant `d` from 3 to `2^31 - 1` that is no power of two), `select i1
//! c, i64 a, i64 b` (both arms constants),
//! `llvm.smax.i64` and `llvm.smin.i64`, each on such values or constants;
//! `icmp sgt`, `slt` or `ugt` (#1229) `i64 a, b` and `trunc i64 a to iK`
//! (`K <= 32`) read them. Each 64-bit instruction becomes its [`Group`] of
//! 32-bit instructions (`crate::llvm_two64_groups` states each one).
//!
//! The groups carry no flags (a flag only adds poison). The result is a
//! 32-bit function, which every certificate reads as it is; each group is
//! a lemma proved against the 64-bit reading (`crate::lift_two64`): when
//! the 64-bit instruction is not poison, its words are the group's words,
//! not poison. A 64-bit result word, a `store i64` into the return slot
//! (#998) or a local `ret i64` (#1603, `crate::llvm_ret`), is its two
//! words. Refused: any other 64-bit instruction, a 64-bit `phi`, a 64-bit
//! parameter other than `i64 noundef %v`, an array,
//! a read of a value no instruction defines (a 64-bit value is read only
//! through its words), and a name defined twice (a group's name taken).

use crate::llvm_ir::{Arg, Blk, Func, Ins, Kind, Param, Term};
use recant_lift::two64::FORM;
use std::collections::BTreeSet;

/// The start of each refusal of the two-word form.
pub const REFUSED: &str = "read as two-word `i64` values: ";

/// A 64-bit instruction of the 64-bit reading and the 32-bit instructions
/// that stand for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    /// The 64-bit instruction.
    pub wide: Ins,
    /// Its group, in order.
    pub words: Vec<Ins>,
}

/// Read function `@symbol` of `ir` as two-word `i64` values: the 32-bit
/// function, its groups in [`Func::groups`], or why the form does not hold.
pub fn read(ir: &str, symbol: &str) -> Result<Func, String> {
    read_gated(&crate::llvm_ir::gate(ir)?, symbol)
}

/// Read function `@symbol` of the gated IR `gated` as two-word `i64`
/// values: the 32-bit function, its groups in [`Func::groups`], or why the
/// form does not hold.
pub fn read_gated(gated: &crate::llvm_ir::Gated<'_>, symbol: &str) -> Result<Func, String> {
    expand(&crate::llvm_ir::read_at_gated(
        gated,
        symbol,
        &[],
        (true, false),
    )?)
}

pub(crate) fn or_slices(
    read: Result<Func, String>,
    gated: &crate::llvm_ir::Gated<'_>,
    symbol: &str,
    slices: &[(&str, u32)],
) -> Result<Func, String> {
    if read.is_err()
        && !slices.is_empty()
        && gated.target().bits() == 32
        && let Ok(f) = crate::llvm_ir::read_at_gated(gated, symbol, slices, (true, false))
        && f.memory
            .as_ref()
            .is_some_and(|m| m.arrays.iter().any(|a| a.slice))
        && let Ok(words) = expand_with(&f, false, true)
    {
        return Ok(words);
    }
    crate::llvm_wide128_two::or_slices(read, gated, symbol, slices)
}

fn is_wide(i: &Ins) -> bool {
    i.width > 32
        || matches!(
            i.kind,
            Kind::Icmp { w: 33.., .. }
                | Kind::Cast { from: 33.., .. }
                | Kind::Load { from: 33.., .. }
                | Kind::Store { from: 33.., .. }
        )
}

/// The 32-bit function of `f` (read at 64 bits), each 64-bit instruction
/// as its group.
pub fn expand(f: &Func) -> Result<Func, String> {
    expand_with(f, false, false)
}

/// [`expand`]; with `wide` (#1017, the reading beside four-word `i128`
/// values, `crate::llvm_wide128_two`), a 64-bit `phi` is its two word
/// phis (`crate::llvm_two64_phi`) and `zext i8` is a group as `zext i16`
/// is; with `sliced`, a function with slice parameters whose run-time
/// indexed accesses are 32 bits or fewer (stores on slice arrays only)
/// is read, a 64-bit `phi` as its two word phis (#507).
pub(crate) fn expand_with(f: &Func, wide: bool, sliced: bool) -> Result<Func, String> {
    let refuse = |what: String| format!("{REFUSED}{what} ({FORM})");
    let sliced = sliced && !f.slices.is_empty();
    let wide_slice = |array: usize| {
        f.memory.as_ref().is_some_and(|m| {
            let a = &m.arrays[array];
            a.slice
                && a.shadow.is_some()
                && a.width == 32
                && f.slices
                    .iter()
                    .find(|s| s.ptr == a.name)
                    .is_some_and(|s| s.capacity.checked_mul(2) == Some(a.len()))
        })
    };
    let narrow = f
        .blocks
        .iter()
        .flat_map(|b| &b.insts)
        .all(|i| match i.kind {
            Kind::Load { .. } => i.width <= 32,
            Kind::Store {
                array, off, from, ..
            } => {
                (i.width <= 32 || (i.width == 64 && off == 0 && from == 32 && wide_slice(array)))
                    && f.memory.as_ref().is_some_and(|m| m.arrays[array].slice)
            }
            _ => true,
        });
    if let Some(m) = &f.memory
        && ((m.indexed && !(sliced && narrow))
            || m.arrays
                .iter()
                .any(|a| a.shadow.is_some() && !(sliced && a.slice))
            || (!f.slices.is_empty() && !sliced)
            || m.arrays.iter().any(|a| a.init.is_some()))
    {
        return Err(refuse(
            "a two-word `i64` value in a function with run-time indexed arrays".into(),
        ));
    }
    let memory = f.memory.as_ref().map(|m| {
        let mut words = Vec::with_capacity(m.words.len());
        for w in &m.words {
            if w.width == 64 {
                let step = 4 / (m.arrays[w.array].width / 8);
                words.push(crate::llvm_mem::Word {
                    array: w.array,
                    index: w.index,
                    width: 32,
                    stored: w.stored,
                });
                words.push(crate::llvm_mem::Word {
                    array: w.array,
                    index: w.index + step,
                    width: 32,
                    stored: w.stored,
                });
            } else {
                words.push(w.clone());
            }
        }
        crate::llvm_mem::Memory { words, ..m.clone() }
    });
    let mut rets = Vec::with_capacity(f.rets.len());
    for &w in &f.rets {
        if w == 64 {
            rets.push(32);
            rets.push(32);
        } else {
            rets.push(w);
        }
    }
    let mut params = Vec::new();
    for p in &f.params {
        if p.width <= 32 {
            params.push(p.clone());
        } else if p.width == 64 && p.noundef && p.range.is_none() && !p.name.is_empty() {
            for w in ["lo", "hi"] {
                params.push(Param {
                    name: format!("{}.{w}", p.name),
                    width: 32,
                    noundef: true,
                    range: None,
                });
            }
        } else {
            return Err(refuse(format!(
                "64-bit parameter `%{}` other than `i64 noundef %{}`",
                p.name, p.name
            )));
        }
    }
    let word_counts = word_shift_counts(f);
    let (mut blocks, mut groups) = (Vec::new(), Vec::new());
    let mut wide_stores = 0usize;
    for b in &f.blocks {
        let mut phis = Vec::with_capacity(b.phis.len());
        for p in &b.phis {
            match (p.width > 32, wide || sliced) {
                (false, _) => phis.push(p.clone()),
                (true, true) => phis.extend(
                    crate::llvm_two64_phi::split(p)
                        .ok_or_else(|| refuse(format!("64-bit phi `%{}`", p.name)))?,
                ),
                (true, false) => return Err(refuse(format!("64-bit phi `%{}`", p.name))),
            }
        }
        let mut insts = Vec::new();
        for i in &b.insts {
            if !is_wide(i) {
                insts.push(i.clone());
                continue;
            }
            if sliced
                && i.width == 64
                && let Kind::Store {
                    array,
                    off: 0,
                    base,
                    len,
                    idx,
                    from: 32,
                    val,
                } = &i.kind
                && wide_slice(*array)
                && *len >= 2
            {
                let (lo, hi) = crate::llvm_two64_groups::words(val).ok_or_else(|| {
                    refuse("a 64-bit slice store value outside the two-word form".into())
                })?;
                let aname = f
                    .memory
                    .as_ref()
                    .map_or("", |m| m.arrays[*array].name.as_str());
                let idx2 = format!("{aname}.idx.{wide_stores}");
                wide_stores += 1;
                insts.push(Ins {
                    name: Some(idx2.clone()),
                    width: 32,
                    kind: Kind::Bin {
                        op: "shl".into(),
                        flags: vec!["nuw".into()],
                        a: idx.clone(),
                        b: Arg::Int(1),
                    },
                });
                insts.push(Ins {
                    name: None,
                    width: 32,
                    kind: Kind::Store {
                        array: *array,
                        off: 0,
                        base: *base,
                        len: *len,
                        idx: Arg::Local(idx2.clone()),
                        from: 32,
                        val: lo,
                    },
                });
                insts.push(Ins {
                    name: None,
                    width: 32,
                    kind: Kind::Store {
                        array: *array,
                        off: 1,
                        base: *base + 1,
                        len: *len - 1,
                        idx: Arg::Local(idx2),
                        from: 32,
                        val: hi,
                    },
                });
                continue;
            }
            let byte = matches!(&i.kind, Kind::Cast { op, from: 8, .. } if op == "zext");
            let word_shift = match &i.kind {
                Kind::Bin {
                    op,
                    b: Arg::Local(n),
                    ..
                } if op == "shl" && i.width == 64 => word_counts.contains(n.as_str()),
                _ => true,
            };
            let group = (word_shift && (wide || !byte))
                .then(|| crate::llvm_two64_groups::group(i))
                .flatten();
            let words = group.ok_or_else(|| {
                refuse(format!(
                    "64-bit instruction `%{}` outside the two-word form",
                    i.name.as_deref().unwrap_or_default()
                ))
            })?;
            insts.extend(words.iter().cloned());
            groups.push(Group {
                wide: i.clone(),
                words,
            });
        }
        let term = match &b.term {
            Term::Ret(vs) => {
                let mut expanded = Vec::with_capacity(rets.len());
                for (v, &w) in vs.iter().zip(&f.rets) {
                    if w == 64 {
                        let (lo, hi) = crate::llvm_two64_groups::words(v).ok_or_else(|| {
                            refuse("a 64-bit stored word outside the two-word form".into())
                        })?;
                        expanded.push(lo);
                        expanded.push(hi);
                    } else {
                        expanded.push(v.clone());
                    }
                }
                Term::Ret(expanded)
            }
            t => t.clone(),
        };
        blocks.push(Blk {
            phis,
            insts,
            term,
            ..b.clone()
        });
    }
    let g = Func {
        params,
        rets,
        blocks,
        memory,
        groups,
        ..f.clone()
    };
    defined_once(&g).map_err(refuse)?;
    Ok(g)
}

fn word_shift_counts(f: &Func) -> BTreeSet<&str> {
    let insts = f.blocks.iter().flat_map(|block| &block.insts);
    let used: BTreeSet<_> = insts
        .clone()
        .filter_map(|i| match &i.kind {
            Kind::Bin {
                op,
                b: Arg::Local(n),
                ..
            } if i.width == 64 && op == "shl" => Some(n.as_str()),
            _ => None,
        })
        .collect();
    insts
        .filter_map(|i| match &i.kind {
            Kind::Cast {
                op,
                from: 32,
                flags,
                ..
            } if i.width == 64 && op == "zext" && flags.iter().any(|f| f == "nneg") => {
                i.name.as_deref().filter(|n| used.contains(n))
            }
            _ => None,
        })
        .collect()
}

/// Every name of `f` defined once, and every value read defined.
fn defined_once(f: &Func) -> Result<(), String> {
    let mut defined = BTreeSet::new();
    let names = f
        .params
        .iter()
        .map(|p| p.name.as_str())
        .chain(f.blocks.iter().flat_map(|b| {
            b.phis
                .iter()
                .map(|p| p.name.as_str())
                .chain(b.insts.iter().filter_map(|i| i.name.as_deref()))
        }));
    for n in names {
        if !defined.insert(n) {
            return Err(format!("the two-word name `%{n}` is taken"));
        }
    }
    let read = |a: &Arg| match a {
        Arg::Local(n) if !defined.contains(n.as_str()) => Err(format!(
            "`%{n}` is read but not defined in the two-word reading (a 64-bit value is read only through its words)"
        )),
        _ => Ok(()),
    };
    for b in &f.blocks {
        for p in &b.phis {
            p.incoming.iter().try_for_each(|(a, _)| read(a))?;
        }
        for i in &b.insts {
            operands(&i.kind).into_iter().try_for_each(read)?;
        }
        match &b.term {
            Term::CondBr(c, ..) => read(c)?,
            Term::Ret(vs) => vs.iter().try_for_each(read)?,
            Term::Br(_) | Term::Beyond => {}
        }
    }
    Ok(())
}

/// The operands an instruction reads.
pub(crate) fn operands(k: &Kind) -> Vec<&Arg> {
    match k {
        Kind::Bin { a, b, .. } | Kind::Icmp { a, b, .. } => vec![a, b],
        Kind::Select(c, a, b) => vec![c, a, b],
        Kind::Cast { a, .. } | Kind::Freeze(a) | Kind::Assume(a) => vec![a],
        Kind::Intrinsic(_, args) => args.iter().map(|(a, _)| a).collect(),
        Kind::Call(_, args) => args.iter().map(|(_, a)| a).collect(),
        Kind::NoPanic { c, .. } => vec![c],
        Kind::Load { idx, .. } => vec![idx],
        Kind::Store { idx, val, .. } => vec![idx, val],
    }
}

#[cfg(test)]
mod meter_tests {
    #[test]
    fn llvm_two64_read_charges_each_attempt_once() {
        let ir = "target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"\ntarget triple = \"x86_64-unknown-linux-gnu\"\n";
        let (r, w) = recant_meter::measure(|| super::read(ir, "missing"));
        assert!(r.is_err());
        assert_eq!(w.get(recant_meter::Unit::SmtIr), ir.len() as u64);
    }
}
