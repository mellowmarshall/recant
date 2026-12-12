use crate::llvm_ir::{Arg, Blk, Ins, Kind, Phi, Term, split_top};
use crate::llvm_mem::Reader;
use crate::llvm_slice_field_alias::{FieldDecl, attach_scopes};
use crate::llvm_slice_field_guard::{Block, bare_local, collect_blocks, local_mentions};
use crate::llvm_slice_field_i16_loop::reaches_without;
use crate::llvm_slice_field_wide_guard::{block_dominates, non_panic_graph, path_exists};
use std::collections::{BTreeMap, BTreeSet};

const MAX_CLEAR_CAPACITY: u32 = 1024;

#[derive(Clone, Debug)]
struct ClearPlan {
    arr: usize,
    capacity: u32,
    byte_len_ssa: String,
}

#[derive(Debug, Default)]
pub(crate) struct ClearState {
    active: bool,
    base_ptrs: BTreeSet<String>,
    plans: BTreeMap<usize, ClearPlan>,
}

impl ClearState {
    pub(crate) fn line(
        &self,
        mem: &mut Reader<'_>,
        (line_no, name, op, tail): (usize, Option<&str>, &str, &str),
        (label, phis, insts, blocks): (&mut String, &mut Vec<Phi>, &mut Vec<Ins>, &mut Vec<Blk>),
    ) -> Result<bool, String> {
        if !self.active {
            return Ok(false);
        }
        if op == "load"
            && let Some(n) = name
            && self.base_ptrs.contains(n)
            && split_top(tail).first().map(|t| t.trim()) == Some("ptr")
        {
            return Ok(true);
        }
        let Some(plan) = self.plans.get(&line_no) else {
            return Ok(false);
        };
        let is_ms = (op == "tail" && tail.starts_with("call void @llvm.memset."))
            || (op == "call" && tail.starts_with("void @llvm.memset."));
        if !is_ms {
            return Err(format!("expected `llvm.memset` at line {line_no}"));
        }
        if mem.storing() {
            return Err("a store before `llvm.memset`".to_string());
        }
        mem.record_slice_store(plan.arr, "i16")?;
        for k in 0..plan.capacity {
            let cond = format!("memset.{}.c{k}", plan.arr);
            let write_lbl = format!("memset.{}.w{k}", plan.arr);
            let join_lbl = format!("memset.{}.j{k}", plan.arr);
            insts.push(Ins {
                name: Some(cond.clone()),
                width: 1,
                kind: Kind::Icmp {
                    pred: "ult".to_string(),
                    samesign: false,
                    w: 32,
                    a: Arg::Int(u64::from(k * 2)),
                    b: Arg::Local(plan.byte_len_ssa.clone()),
                },
            });
            blocks.push(Blk {
                label: std::mem::replace(label, join_lbl.clone()),
                phis: std::mem::take(phis),
                insts: std::mem::take(insts),
                term: Term::CondBr(Arg::Local(cond), write_lbl.clone(), join_lbl.clone()),
            });
            blocks.push(Blk {
                label: write_lbl,
                phis: Vec::new(),
                insts: vec![Ins {
                    name: None,
                    width: 16,
                    kind: Kind::Store {
                        array: plan.arr,
                        off: 0,
                        base: 0,
                        len: 0,
                        idx: Arg::Int(u64::from(k)),
                        from: 32,
                        val: Arg::Int(0),
                    },
                }],
                term: Term::Br(join_lbl),
            });
        }
        Ok(true)
    }
}

pub(super) fn is_memset_stmt(s: &str) -> bool {
    s.strip_prefix("tail ")
        .unwrap_or(s)
        .starts_with("call void @llvm.memset.")
}

fn split_memset(s: &str) -> Option<(&str, Vec<&str>)> {
    let call = s.strip_prefix("tail ").unwrap_or(s);
    let after = call.strip_prefix("call void @")?;
    let (intr, rest) = after.split_once('(')?;
    let inner = rest.strip_suffix(')')?;
    if !intr.starts_with("llvm.memset.") {
        return None;
    }
    Some((intr, split_top(inner)))
}

fn read_memset_ptr(arg: &str) -> Option<(u32, &str)> {
    let ws: Vec<&str> = arg.split_whitespace().collect();
    if ws.len() != 5 || ws[0] != "ptr" || ws[1] != "nonnull" || ws[2] != "align" {
        return None;
    }
    let align = ws[3].parse::<u32>().ok()?;
    let name = bare_local(ws[4])?;
    Some((align, name))
}

fn is_i16_byte_shl(rhs: &str, len_ssa: &str) -> bool {
    let Some(mut rest) = rhs.strip_prefix("shl ").map(str::trim_start) else {
        return false;
    };
    let mut nuw = false;
    loop {
        if let Some(after) = rest.strip_prefix("nuw ") {
            if nuw {
                return false;
            }
            nuw = true;
            rest = after.trim_start();
        } else if let Some(after) = rest.strip_prefix("nsw ") {
            rest = after.trim_start();
        } else {
            break;
        }
    }
    if !nuw {
        return false;
    }
    let Some(body) = rest.strip_prefix("i32 ") else {
        return false;
    };
    let ps = split_top(body);
    let [lhs, amt] = ps.as_slice() else {
        return false;
    };
    bare_local(lhs.trim()) == Some(len_ssa) && amt.trim() == "1"
}

pub(super) fn classify_clear(blocks: &[Block<'_>], ptr_loads: &[(usize, String)]) -> bool {
    let bases: BTreeSet<&str> = ptr_loads.iter().map(|(_, n)| n.as_str()).collect();
    blocks.iter().any(|blk| {
        blk.body.iter().any(|&(_, s)| {
            is_memset_stmt(s) && local_mentions(s).iter().any(|n| bases.contains(n.as_str()))
        })
    })
}

pub(super) fn clear_keys<'a>(
    cleaned: &[(usize, &str)],
    decls: &[FieldDecl<'a>],
) -> BTreeSet<&'a str> {
    let blocks = collect_blocks(cleaned);
    decls
        .iter()
        .filter(|d| d.mutable && classify_clear(&blocks, &d.ptr_loads))
        .map(|d| d.key)
        .collect()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn analyze_clear(
    blocks: &[Block<'_>],
    panics: &BTreeSet<usize>,
    raw_by_line: &BTreeMap<usize, &str>,
    scope_lists: &BTreeMap<u32, BTreeSet<u32>>,
    own_scopes: &BTreeSet<u32>,
    other_scopes: &BTreeSet<u32>,
    (key, len_off, capacity, len_ssa, len_blk, virt, mutable): (
        &str,
        u32,
        u32,
        &str,
        usize,
        usize,
        bool,
    ),
    ptr_loads: &[(usize, String)],
    state: &mut ClearState,
    claimed_memsets: &mut BTreeSet<usize>,
) -> Result<u32, String> {
    if !mutable {
        return Err(format!(
            "an `llvm.memset` into read-only field slice `%{key}`"
        ));
    }
    if ptr_loads.len() != 1 {
        return Err(format!(
            "duplicate `load ptr` for field slice `%{key}` (`%{}` and `%{}`)",
            ptr_loads[1].1, ptr_loads[0].1
        ));
    }
    let Some(bytes) = capacity.checked_mul(2) else {
        return Err(format!(
            "field-slice capacity {capacity} * 2 bytes for `%{key}` reaches 2^32"
        ));
    };
    if bytes > i32::MAX as u32 {
        return Err(format!(
            "field-slice capacity {capacity} * 2 bytes for `%{key}` reaches 2^31"
        ));
    }
    if capacity > MAX_CLEAR_CAPACITY {
        return Err(format!(
            "field-slice capacity {capacity} for `%{key}` exceeds clear limit {MAX_CLEAR_CAPACITY}"
        ));
    }
    let (base_blk, base_name) = &ptr_loads[0];
    let mut hit: Option<(usize, usize, String)> = None;
    for (bi, blk) in blocks.iter().enumerate() {
        for &(ln, s) in blk.body.iter().chain(blk.term.iter()) {
            let uses = local_mentions(s);
            if !uses.iter().any(|n| n == base_name) {
                continue;
            }
            if let Some((lhs, rhs)) = s.split_once(" = ")
                && bare_local(lhs) == Some(base_name.as_str())
                && rhs.starts_with("load ptr,")
            {
                continue;
            }
            if is_memset_stmt(s) {
                if panics.contains(&bi) {
                    return Err(format!(
                        "line {ln}: field-slice `llvm.memset` in `%{key}` inside a panic block"
                    ));
                }
                let Some((intr, args)) = split_memset(s) else {
                    return Err(format!(
                        "line {ln}: malformed `llvm.memset` on `i16` field slice `%{key}`"
                    ));
                };
                if intr != "llvm.memset.p0.i32" {
                    return Err(format!(
                        "line {ln}: unsupported `llvm.memset` intrinsic `@{intr}` on `i16` field slice `%{key}`"
                    ));
                }
                let [dst_arg, val_arg, len_arg, vol_arg] = args.as_slice() else {
                    return Err(format!(
                        "line {ln}: malformed `llvm.memset` arguments on `i16` field slice `%{key}`"
                    ));
                };
                let Some((align, dst_ptr)) = read_memset_ptr(dst_arg) else {
                    return Err(format!(
                        "line {ln}: unsupported `llvm.memset` destination `{dst_arg}` on `i16` field slice `%{key}`"
                    ));
                };
                if dst_ptr != base_name {
                    return Err(format!(
                        "line {ln}: disallowed use of field-slice pointer `%{base_name}`"
                    ));
                }
                if align != 2 {
                    return Err(format!(
                        "line {ln}: misaligned or over-aligned `llvm.memset` on `i16` field slice `%{key}` (expected `align 2`)"
                    ));
                }
                if val_arg.trim() != "i8 0" {
                    return Err(format!(
                        "line {ln}: non-zero fill byte `{}` in `llvm.memset` on `i16` field slice `%{key}`: only zero clear (`i8 0`) is supported",
                        val_arg.trim()
                    ));
                }
                if vol_arg.trim() != "i1 false" {
                    return Err(format!(
                        "line {ln}: volatile `llvm.memset` on `i16` field slice `%{key}`"
                    ));
                }
                let Some(byte_len_ssa) = len_arg
                    .trim()
                    .strip_prefix("i32 ")
                    .and_then(|x| bare_local(x.trim()))
                else {
                    return Err(format!(
                        "line {ln}: unsupported `llvm.memset` length `{}` on `i16` field slice `%{key}`",
                        len_arg.trim()
                    ));
                };
                if byte_len_ssa == base_name {
                    return Err(format!(
                        "line {ln}: disallowed use of field-slice pointer `%{base_name}`"
                    ));
                }
                if hit.replace((bi, ln, byte_len_ssa.to_string())).is_some() {
                    return Err(format!(
                        "line {ln}: multiple `llvm.memset` calls on `i16` field slice `%{key}`"
                    ));
                }
                continue;
            }
            return Err(format!(
                "line {ln}: disallowed use of field-slice pointer `%{base_name}`: loaded pointer may only be cleared by one `llvm.memset.p0.i32`"
            ));
        }
    }
    let Some((ms_blk, ms_ln, byte_len_ssa)) = hit else {
        return Err(format!(
            "declared mutable `i16` clear field slice `%{key}` has no `llvm.memset`"
        ));
    };
    let (_, adj) = non_panic_graph(blocks, panics);
    let no_cut = BTreeSet::new();
    if !reaches_without(&adj, ms_blk, &no_cut)
        || adj[ms_blk]
            .iter()
            .any(|&next| path_exists(&adj, next, ms_blk))
    {
        return Err(format!(
            "line {ms_ln}: field-slice `llvm.memset` in `%{key}` must be reachable and outside loops"
        ));
    }
    if !block_dominates(&adj, *base_blk, ms_blk) || !block_dominates(&adj, len_blk, ms_blk) {
        return Err(format!(
            "line {ms_ln}: field-slice `llvm.memset` in `%{key}` is not dominated by pointer and length loads"
        ));
    }
    let ms_label = blocks[ms_blk].label.as_str();
    if !ms_label.is_empty()
        && blocks.iter().any(|blk| {
            blk.body.iter().any(|&(_, s)| {
                s.split_once(" = ").is_some_and(|(_, rhs)| {
                    rhs.starts_with("phi ") && rhs.contains(&format!(", %{ms_label} ]"))
                })
            })
        })
    {
        return Err(format!(
            "line {ms_ln}: field-slice `llvm.memset` block `%{ms_label}` feeds a `phi`"
        ));
    }
    let shl_def = blocks.iter().enumerate().find_map(|(bi, blk)| {
        blk.body.iter().find_map(|&(ln, s)| {
            let (lhs, rhs) = s.split_once(" = ")?;
            (bare_local(lhs) == Some(byte_len_ssa.as_str())).then_some((bi, ln, rhs))
        })
    });
    let Some((shl_blk, shl_ln, shl_rhs)) = shl_def else {
        return Err(format!(
            "line {ms_ln}: unsupported `llvm.memset` byte count `%{byte_len_ssa}` on `i16` field slice `%{key}`: expected `shl nuw [nsw] i32 %{len_ssa}, 1` from length at byte {len_off}"
        ));
    };
    if panics.contains(&shl_blk) || !block_dominates(&adj, shl_blk, ms_blk) {
        return Err(format!(
            "line {shl_ln}: field-slice `llvm.memset` byte count `%{byte_len_ssa}` does not dominate clear of `%{key}`"
        ));
    }
    if !is_i16_byte_shl(shl_rhs, len_ssa) {
        return Err(format!(
            "line {shl_ln}: unsupported `llvm.memset` byte count `%{byte_len_ssa}` on `i16` field slice `%{key}`: expected `shl nuw [nsw] i32 %{len_ssa}, 1` from length at byte {len_off}"
        ));
    }
    let raw = raw_by_line.get(&ms_ln).copied().unwrap_or("");
    let Some(ms_sc) = attach_scopes(raw, "alias.scope", scope_lists) else {
        return Err(format!(
            "line {ms_ln}: missing `!alias.scope` metadata on `llvm.memset` for mutable field slice `%{key}`"
        ));
    };
    if !ms_sc.is_disjoint(own_scopes) {
        return Err(format!(
            "line {ms_ln}: overlapping `!alias.scope` between `llvm.memset` and struct header loads of field slice `%{key}`"
        ));
    }
    if !ms_sc.is_disjoint(other_scopes) {
        return Err(format!(
            "line {ms_ln}: overlapping `!alias.scope` on `llvm.memset` into mutable field slice `%{key}`"
        ));
    }
    if let Some(ms_na) = attach_scopes(raw, "noalias", scope_lists)
        && !ms_sc.is_disjoint(&ms_na)
    {
        return Err(format!(
            "line {ms_ln}: self-overlapping `!noalias` on `llvm.memset` into mutable field slice `%{key}`"
        ));
    }
    let mut names: BTreeSet<String> = blocks.iter().map(|blk| blk.label.clone()).collect();
    for blk in blocks {
        for &(_, s) in blk.body.iter().chain(blk.term.iter()) {
            names.extend(local_mentions(s));
        }
    }
    for k in 0..capacity {
        for cand in [
            format!("memset.{virt}.c{k}"),
            format!("memset.{virt}.s{k}"),
            format!("memset.{virt}.w{k}"),
            format!("memset.{virt}.j{k}"),
        ] {
            if names.contains(&cand) {
                return Err(format!(
                    "line {ms_ln}: synthetic clear name collision on `%{cand}`"
                ));
            }
        }
    }
    claimed_memsets.insert(ms_ln);
    state.base_ptrs.insert(base_name.clone());
    state.plans.insert(
        ms_ln,
        ClearPlan {
            arr: virt,
            capacity,
            byte_len_ssa,
        },
    );
    state.active = true;
    Ok(bytes)
}

pub(super) fn verify_memsets_owned(
    cleaned: &[(usize, &str)],
    claimed_memsets: &BTreeSet<usize>,
) -> Result<(), String> {
    for &(ln, raw) in cleaned {
        if is_memset_stmt(raw.trim()) && !claimed_memsets.contains(&ln) {
            return Err(format!(
                "line {ln}: an `llvm.memset` outside declared mutable field slices"
            ));
        }
    }
    Ok(())
}
