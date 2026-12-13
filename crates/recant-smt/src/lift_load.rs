//! The lemmas of the `load` rule (#368): a run-time load
//! ([`crate::llvm_mem`], `Kind::Load`) in the structural lift check
//! ([`crate::lift_struct`]), whose statement is `v ^= m[base + bounded(x)]`
//! (MXOR) into the value's fresh ancilla or, for a forwarded read-only return
//! load (#683), directly into the output copy `out ^= m[base + bounded(x)]`,
//! or, for a byte that feeds only one reflected-CRC byte step of an
//! in-place loop (#777, [`crate::lift_loop_crc_byte`]), directly into the
//! loop's state variable; `x` is the index's read and `base` the array's
//! first data word in the checker's own layout.
//!
//! **The memory.** The lifted program's data memory is the LLVM data
//! memory [`crate::llvm_mem::DATA`]: the R-MIR run starts with the words
//! the caller and the loader left (`crate::lift_mem` proves the wrapper
//! puts them there), and no statement of the checked program writes it
//! outside the shadows of written arrays: every statement of the compute
//! half is matched to a rule, the only `EXCH`s are the fill and the stores
//! of `crate::lift_store` (each inside a shadow, by its bound lemma), and
//! the uncompute half is the compute half inverted. So every MXOR of an
//! array that no store writes reads the memory the LLVM load reads; a
//! load of a written array has `crate::lift_store`'s value lemma.
//!
//! **The value lemma.** From the index word `x0` (below `2^from`, the
//! zero extension of the index bits unless poison), the R-MIR word
//! `select data (base + x0)` is the zero extension of the reading's load
//! (of `width` bits) unless the index is poison, and below `2^width`. For
//! an array narrower than 32 bits, its premise is the layout's: each
//! element sits zero-extended in its data word (the `lift` and `lift-sim`
//! certificates state it as `pre_narrow_*` premises, or the tables' words). A load at a poison index is
//! undefined behaviour: a precondition of the reading, as a branch on
//! poison is (the `lift` and `lift-sim` certificates refute it instead,
//! `oob`).
//!
//! **The bound lemma.** The index, unless poison, is below the array's
//! length: on the reading of the instruction that defines it, its
//! operands free (or on free bits of its width, for a parameter or a phi;
//! a phi of constants as one of them, `crate::lift_load_phi`, #539; or on
//! the constant). On RV32IM a `zext` to `i32` whose every use is an access
//! index is part of the access (#545), so the index is its operand, as on
//! x86-64; a `zext` with another use is read on a free operand. So the
//! index word of every run that reaches the
//! load and has no undefined behaviour is below the length: the LLVM load
//! reads inside its array, which the reading's `select` stands for, and
//! the MXOR's address `base + x0` is below `base + len <= msize` (the
//! layout: no `SMem` stop).

use crate::cert::{Certificate, Claim, two_checks};
use crate::lift_rules::{self, below, rename_operands};
use crate::llvm_bv::{self, V};
use crate::llvm_ir::{Arg, Func, Ins, Kind};
use crate::smtlib::{Script, Sort, and, app, eq, extract, lit, not, zext};
use std::collections::HashMap;

/// Effective masking length of a run-time load, in lockstep with
/// `recant_lift::memory::Memory::load_mask_len` (#695, #773). A slice
/// masks only an offset-0 load with a run-time index into a padded
/// power-of-two `slot_len() > 1`; every other slice load is `0`. Any
/// other array masks by `slot_len()` at offset 0, else by the exact
/// remaining length `len`.
pub(crate) fn mask_len(f: &Func, i: &Ins) -> u32 {
    let Kind::Load {
        array,
        off,
        len,
        idx,
        ..
    } = &i.kind
    else {
        return 0;
    };
    let Some(mem) = f.memory.as_ref() else {
        return *len;
    };
    let a = &mem.arrays[*array];
    if a.slice && a.shadow.is_some() {
        return *len;
    }
    if a.slice {
        if *off == 0 && !matches!(idx, Arg::Int(_)) {
            let slots = a.slot_len().expect("slot_len checked by layout");
            if slots > 1 && slots.is_power_of_two() {
                return slots;
            }
        }
        return 0;
    }
    if *off == 0 {
        a.slot_len().expect("slot_len checked by layout")
    } else {
        *len
    }
}

/// The value and bound lemmas of run-time load `i` of `f`.
/// A load of a written array reads the function's own memory: its value
/// lemma is `crate::lift_store`'s.
pub fn lemmas(f: &Func, i: &Ins) -> Result<Vec<Certificate>, String> {
    let (written, is_slice) = match &i.kind {
        Kind::Load { array, .. } => {
            let m = f.memory.as_ref();
            let wr = m.is_some_and(|m| m.arrays[*array].shadow.is_some());
            let sl = m.is_some_and(|m| f.slices.iter().any(|s| s.ptr == m.arrays[*array].name));
            (wr, sl)
        }
        _ => (false, false),
    };
    let val = match written {
        true => crate::lift_store::load_lemma(f, i)?,
        false => value(i, is_slice, mask_len(f, i))?,
    };
    let bnd = match is_slice {
        true => cfg_bound(f, true)?,
        false => bound(f, i)?,
    };
    Ok(vec![val, bnd])
}

/// The access's base, length, index and index width (a run-time load's,
/// or a run-time store's for its bound, `crate::lift_store`).
fn parts(i: &Ins) -> Result<(u32, u32, &Arg, u32), String> {
    match &i.kind {
        Kind::Load {
            base,
            len,
            idx,
            from,
            ..
        }
        | Kind::Store {
            base,
            len,
            idx,
            from,
            ..
        } => Ok((*base, *len, idx, *from)),
        _ => Err("not a run-time load".into()),
    }
}

/// The value lemma (the module documentation).
pub(crate) fn value(i: &Ins, is_slice: bool, eff_len: u32) -> Result<Certificate, String> {
    let (base, len, idx, from) = parts(i)?;
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt lift-rule lemma: load at base {base}\nclaim: the R-MIR word of m[base + x0] in the data memory is the LLVM reading's load, unless its index is poison"
    ));
    s.declare(crate::llvm_mem::DATA, Sort::Mem);
    let (x, iv, env) = match idx {
        Arg::Local(_) => {
            let b = s.declare("b0", Sort::Bv(from));
            let p = s.declare("p0", Sort::Bool);
            let x = s.declare("x0", Sort::Bv(32));
            let same = if from > 32 {
                eq(&x, &extract(31, 0, &b))
            } else {
                eq(&x, &zext(32 - from, &b))
            };
            let held = app("=>", &[&not(&p), &same]);
            s.assert_named("operand_0", &and(&[held, below(&x, from)]));
            let iv = llvm_bv::value(&b, &p, from);
            (x, iv.clone(), HashMap::from([("a0".to_string(), iv)]))
        }
        Arg::Int(v) => (
            lit(32, *v),
            llvm_bv::value(&lit(from, *v), "false", from),
            HashMap::new(),
        ),
        Arg::Poison | Arg::Undef => return Err("a load at a poison or undef index".into()),
    };
    // A masked slice load (#773) needs the exact bound too: it is what
    // makes `x0 & (slots - 1)` equal `x0`. The slice's bound lemma
    // (`cfg_bound`) proves it apart.
    if !is_slice || eff_len > 0 {
        s.assert_named("bound", &crate::lift_store::bounded(&iv, from, len));
    }
    let mut renamed = i.clone();
    rename_operands(&mut renamed.kind);
    renamed.name = Some("r".into());
    let v = llvm_bv::inst(&mut s, &env, &renamed)?;
    let addr = crate::lift_store::smt_bounded_address(base, eff_len, &x);
    let got = app("select", &[crate::llvm_mem::DATA, &addr]);
    if i.width < 32 {
        // the layout: a narrow array's element zero-extended in its word
        s.assert_named("layout", &below(&got, i.width));
    }
    let premises = s.clone();
    let exact = app(
        "=>",
        &[&not(&v.poison), &eq(&got, &zext(32 - i.width, &v.bits))],
    );
    s.assert_named("rule_differs", &not(&and(&[exact, below(&got, i.width)])));
    Ok(Certificate {
        claim: Claim::LiftRule,
        name: "lift-rule load".into(),
        query: two_checks(&premises, &s),
        inputs: vec![x],
        lemmas: Vec::new(),
        refine: None,
    })
}

/// The bound lemma (the module documentation), of a run-time load or
/// store.
pub(crate) fn bound(f: &Func, i: &Ins) -> Result<Certificate, String> {
    let (_, len, idx, from) = parts(i)?;
    if matches!(i.kind, Kind::Store { array, .. }
        if f.memory.as_ref().is_some_and(|m| m.arrays[array].slice))
    {
        return cfg_bound(f, true);
    }
    let access = match i.kind {
        Kind::Store { .. } => "store",
        _ => "load",
    };
    let mut s = Script::new();
    s.declare(crate::llvm_mem::DATA, Sort::Mem);
    let def = match idx {
        Arg::Local(n) => f
            .blocks
            .iter()
            .flat_map(|b| &b.insts)
            .find(|d| d.name.as_deref() == Some(n.as_str())),
        _ => None,
    };
    let wider_than_len = from >= 32 || (1u64 << from) > u64::from(len);
    let has_panic = f.blocks.iter().any(|b| {
        b.insts
            .iter()
            .any(|ins| matches!(ins.kind, Kind::NoPanic { .. }))
    });
    let (what, v) = match (idx, def) {
        (Arg::Int(k), _) => (
            "a constant".to_string(),
            llvm_bv::value(&lit(from, *k), "false", from),
        ),
        (Arg::Local(_), Some(d)) => {
            let locally_bounded = match &d.kind {
                Kind::Bin { op, a, b, .. } if op == "and" => {
                    matches!(a, Arg::Int(_)) || matches!(b, Arg::Int(_))
                }
                Kind::Bin { op, b, .. } if matches!(op.as_str(), "lshr" | "urem") => {
                    matches!(b, Arg::Int(_))
                }
                Kind::Cast { op, from: w, .. } if op == "zext" => {
                    *w < 32 && (1u64 << *w) <= u64::from(len)
                }
                _ => false,
            };
            if access == "load" && wider_than_len && has_panic && !locally_bounded {
                return cfg_bound(f, false);
            }
            defined_index(&mut s, d)?
        }
        (Arg::Local(n), None) => match crate::lift_load_phi::constants(&mut s, f, n, from) {
            Some(v) => ("a `phi` of constants".to_string(), v),
            None => {
                if access == "load" && wider_than_len && has_panic {
                    return cfg_bound(f, false);
                }
                let b = s.declare("b", Sort::Bv(from));
                let p = s.declare("p", Sort::Bool);
                (
                    "free bits (a parameter or a phi)".to_string(),
                    llvm_bv::value(&b, &p, from),
                )
            }
        },
        _ => return Err("a load at a poison or undef index".into()),
    };
    s.comment(&format!(
        "recant-smt lift-rule lemma: {access} bound below {len} on {what}\nclaim: the index of the run-time {access}, unless poison, is below its array's length"
    ));
    let premises = s.clone();
    let inside = app(
        "bvult",
        &[&zext(32 - from, &v.bits), &lit(32, u64::from(len))],
    );
    s.assert_named("bound_fails", &not(&app("=>", &[&not(&v.poison), &inside])));
    Ok(Certificate {
        claim: Claim::LiftRule,
        name: format!("lift-rule {access} bound"),
        query: two_checks(&premises, &s),
        inputs: vec![v.bits],
        lemmas: Vec::new(),
        refine: None,
    })
}

/// The reading of index definition `d` for the bound lemma, with what it
/// reads: `d` on free operands ([`defined`]). On RV32IM a `zext` to `i32`
/// whose every use is an access index is part of the access (#545,
/// [`crate::llvm_index_zext`]), so the definition read is its operand's,
/// as on x86-64: `count_lengths`' `and i8 %_11, 15` is bounded at 15 by
/// its own reading. A `zext` with another use is the definition, read on
/// a free operand: below `2^K`, as the lifter bounds it (recant-lift
/// `memory`). The special reading of a `zext` of a mask (#540) is gone:
/// no lifted line needs it.
fn defined_index(s: &mut Script, d: &Ins) -> Result<(String, V), String> {
    let rule = lift_rules::matched(d)?.rule.name;
    Ok((format!("its definition `{rule}`"), defined(s, d)?))
}

/// The reading of instruction `d` on free operands (bits and poison).
fn defined(s: &mut Script, d: &Ins) -> Result<V, String> {
    let m = lift_rules::matched(d)?;
    let mut env = HashMap::new();
    for (k, (a, w)) in m.args.iter().enumerate() {
        if let Arg::Local(_) = a {
            let b = s.declare(&format!("b{k}"), Sort::Bv(*w));
            let p = s.declare(&format!("p{k}"), Sort::Bool);
            env.insert(format!("a{k}"), llvm_bv::value(&b, &p, *w));
        }
    }
    let mut renamed = d.clone();
    rename_operands(&mut renamed.kind);
    renamed.name = Some("r".into());
    llvm_bv::inst(s, &env, &renamed)
}

/// Whole-CFG bound lemma for loads whose bound is established by CFG guards
/// rather than a local index definition (placed slices, or a guarded-panic
/// constant-table load). Proves on the summarized unrolled function that no
/// reachable load index is poison or out of bounds.
fn cfg_bound(f: &Func, is_slice: bool) -> Result<Certificate, String> {
    if let Some(c) = crate::lift_store_loop_lemma::access(f)? {
        return Ok(c);
    }
    let g = crate::llvm_summary::summarized(f);
    let mut s = Script::new();
    let writes_slice = is_slice
        && f.memory
            .as_ref()
            .is_some_and(|m| m.arrays.iter().any(|a| a.slice && a.shadow.is_some()));
    let (label, access, claim_tail, fail_name) = if writes_slice {
        (
            "slice access bound",
            "load or store",
            "at or past the slice length, or at or past the placed capacity",
            "slice_bound_fails",
        )
    } else if is_slice {
        (
            "slice load bound",
            "load",
            "at or past the slice length, or at or past the placed capacity",
            "slice_bound_fails",
        )
    } else {
        (
            "cfg load bound",
            "load",
            "or at or past the array length",
            "cfg_bound_fails",
        )
    };
    s.comment(&format!(
        "recant-smt lift-rule lemma: {label} of {}
claim: on every input meeting the preconditions no run reaches a {access} whose index is poison, {claim_tail}",
        f.name
    ));
    let tables = crate::llvm_mem::declare(&mut s, &g);
    let r =
        crate::llvm_walk::encode_poison(&mut s, &g, "b").map_err(|e| format!("{label}: {e}"))?;
    for (n, t) in r.pre.iter().chain(tables.iter().flatten()) {
        s.assert_named(n, t);
    }
    let premises = s.clone();
    s.assert_named(fail_name, &r.oob);
    Ok(Certificate {
        claim: Claim::LiftRule,
        name: format!("lift-rule {label}"),
        query: two_checks(&premises, &s),
        inputs: r.params,
        lemmas: Vec::new(),
        refine: None,
    })
}
