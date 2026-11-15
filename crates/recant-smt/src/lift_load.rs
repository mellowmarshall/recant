//! The lemmas of the `load` rule (#368): a run-time load
//! ([`crate::llvm_mem`], `Kind::Load`) in the structural lift check
//! ([`crate::lift_struct`]), whose statement is `v ^= m[base + x]` (MXOR)
//! into the value's fresh ancilla, `x` the index's read and `base` the
//! array's first data word in the checker's own layout.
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
//! the constant). On RV32IM a `zext` of an `and` or `lshr` by a constant
//! is read with that instruction under it (#540), as the lifter bounds it. So the index word of every run that reaches the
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
        false => value(i, is_slice)?,
    };
    let bnd = match is_slice {
        true => slice_bound(f)?,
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
fn value(i: &Ins, is_slice: bool) -> Result<Certificate, String> {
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
    if !is_slice {
        s.assert_named("bound", &crate::lift_store::bounded(&iv, from, len));
    }
    let mut renamed = i.clone();
    rename_operands(&mut renamed.kind);
    renamed.name = Some("r".into());
    let v = llvm_bv::inst(&mut s, &env, &renamed)?;
    let eff_len = if is_slice { 0 } else { len };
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
    let (what, v) = match (idx, def) {
        (Arg::Int(k), _) => (
            "a constant".to_string(),
            llvm_bv::value(&lit(from, *k), "false", from),
        ),
        (Arg::Local(_), Some(d)) => defined_index(&mut s, f, d)?,
        (Arg::Local(n), None) => match crate::lift_load_phi::constants(&mut s, f, n, from) {
            Some(v) => ("a `phi` of constants".to_string(), v),
            None => {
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
/// reads: `d` on free operands ([`defined`]), except a `zext` whose
/// operand is an `and` or an `lshr` by a constant (#540). On RV32IM the
/// index is the `i32` word itself, so a `zext i8 (and x, 15) to i32`
/// is the definition, and on free operands it is only below `2^8`. The
/// lifter keeps the mask's bound through the `zext` (recant-lift
/// `memory`, its `maxes`): here the masking instruction is read too, on
/// free operands, and the `zext` on its value. Each is LLVM's own
/// semantics ([`llvm_bv::inst`]), so the reading adds only true premises.
/// On x86-64 the `zext` to `i64` is part of the access, and the
/// definition is the `and` itself: nothing changes there.
fn defined_index(s: &mut Script, f: &Func, d: &Ins) -> Result<(String, V), String> {
    let mask = match &d.kind {
        Kind::Cast {
            op, a: Arg::Local(x), ..
        } if op == "zext" => f
            .blocks
            .iter()
            .flat_map(|b| &b.insts)
            .find(|e| e.name.as_deref() == Some(x.as_str()))
            .filter(|e| {
                matches!(&e.kind, Kind::Bin { op, b: Arg::Int(_), .. } if op == "and" || op == "lshr")
            }),
        _ => None,
    };
    let rule = lift_rules::matched(d)?.rule.name;
    let Some(e) = mask else {
        return Ok((format!("its definition `{rule}`"), defined(s, d)?));
    };
    let masked = defined(s, e)?;
    let mut z = d.clone();
    rename_operands(&mut z.kind);
    z.name = Some("z".into());
    let v = llvm_bv::inst(s, &HashMap::from([("a0".to_string(), masked)]), &z)?;
    let inner = lift_rules::matched(e)?.rule.name;
    Ok((format!("its definition `{rule}` of `{inner}`"), v))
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

/// Whole-CFG bound lemma for loads on a placed slice: proves on the
/// summarized unrolled function that no reachable load index is poison, at or
/// past the slice's run-time length, or at or past the placed capacity.
fn slice_bound(f: &Func) -> Result<Certificate, String> {
    let g = crate::llvm_summary::summarized(f);
    let mut s = Script::new();
    s.comment(&format!(
        "recant-smt lift-rule lemma: slice load bound of {}
claim: on every input meeting the preconditions no run reaches a load whose index is poison, at or past the slice length, or at or past the placed capacity",
        f.name
    ));
    let tables = crate::llvm_mem::declare(&mut s, &g);
    let r = crate::llvm_walk::encode_poison(&mut s, &g, "b")
        .map_err(|e| format!("slice load bound: {e}"))?;
    for (n, t) in r.pre.iter().chain(tables.iter().flatten()) {
        s.assert_named(n, t);
    }
    let premises = s.clone();
    s.assert_named("slice_bound_fails", &r.oob);
    Ok(Certificate {
        claim: Claim::LiftRule,
        name: "lift-rule slice load bound".into(),
        query: two_checks(&premises, &s),
        inputs: r.params,
        lemmas: Vec::new(),
        refine: None,
    })
}
