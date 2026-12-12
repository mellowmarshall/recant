use crate::error::Error;
use crate::llvm::{Block, Inst, Op, Operand, Pred, Term};
use crate::memory::Reading;
use crate::parse::{Open, Reader, parts};
use crate::slice_field_alias::attach_scopes;
use crate::slice_field_guard::{RawBlk, split_blocks};
use crate::slice_field_i16_loop::reaches_without;
use crate::slice_field_wide_guard::{build_non_panic_cfg, can_reach, dominates};
use std::collections::{HashMap, HashSet};

const MAX_CLEAR_CAP: u32 = 1024;

#[derive(Clone, Debug)]
struct ClearSite {
    virt: usize,
    cap: u32,
    bytes_ssa: String,
}

#[derive(Debug, Default)]
pub(crate) struct ClearState {
    active: bool,
    bases: HashSet<String>,
    sites: HashMap<usize, ClearSite>,
}

impl ClearState {
    pub(super) fn owns_line(&self, ln: usize) -> bool {
        self.sites.contains_key(&ln)
    }

    pub(crate) fn line(
        &self,
        r: &Reader,
        mem: &mut Reading<'_>,
        line: usize,
        s: &str,
        b: &mut Open,
        blocks: &mut Vec<Block>,
    ) -> Result<bool, Error> {
        if !self.active {
            return Ok(false);
        }
        if let Some((lhs, rhs)) = s.split_once(" = ")
            && let Some(name) = lhs.strip_prefix('%').map(|n| n.trim_matches('"'))
            && rhs.trim().starts_with("load ptr,")
            && self.bases.contains(name)
        {
            return Ok(true);
        }
        let Some(site) = self.sites.get(&line) else {
            return Ok(false);
        };
        if !is_memset_call(s) {
            return Err(r.unsupported(line, format!("expected `llvm.memset` at line {line}")));
        }
        if !b.stores.is_empty() || b.writes.any() {
            return Err(r.unsupported(
                line,
                "a store or return-slot write before `llvm.memset`".into(),
            ));
        }
        mem.record_slice_store(r, line, site.virt, 16)?;
        for k in 0..site.cap {
            let cond = format!("memset.{}.c{k}", site.virt);
            let write_lbl = format!("memset.{}.w{k}", site.virt);
            let join_lbl = format!("memset.{}.j{k}", site.virt);
            b.insts.push(Inst {
                name: cond.clone(),
                width: 1,
                arg_width: 32,
                op: Op::Icmp(
                    Pred::Ult,
                    Operand::Const(k * 2),
                    Operand::Local(site.bytes_ssa.clone()),
                ),
                line,
            });
            let head = b.take_split(
                join_lbl.clone(),
                Term::CondBr(Operand::Local(cond), write_lbl.clone(), join_lbl.clone()),
                line,
            );
            blocks.push(head);
            blocks.push(Block {
                label: write_lbl,
                phis: Vec::new(),
                insts: vec![Inst {
                    name: format!("memset.{}.s{k}", site.virt),
                    width: 16,
                    arg_width: 32,
                    op: Op::Store(site.virt, 0, Operand::Const(k), Operand::Const(0)),
                    line,
                }],
                term: Term::Br(join_lbl),
                term_line: line,
            });
        }
        Ok(true)
    }
}

pub(super) fn is_memset_call(t: &str) -> bool {
    t.strip_prefix("tail ")
        .unwrap_or(t)
        .starts_with("call void @llvm.memset.")
}

fn parse_memset_call(t: &str) -> Option<(&str, Vec<&str>)> {
    let call = t.strip_prefix("tail ").unwrap_or(t);
    let after = call.strip_prefix("call void @")?;
    let (intr, rest) = after.split_once('(')?;
    let inner = rest.strip_suffix(')')?;
    if !intr.starts_with("llvm.memset.") {
        return None;
    }
    Some((intr, parts(inner)))
}

fn parse_memset_dst(arg: &str) -> Option<(u32, &str)> {
    let toks: Vec<&str> = arg.split_whitespace().collect();
    if toks.as_slice().len() != 5 {
        return None;
    }
    if toks[0] != "ptr" || toks[1] != "nonnull" || toks[2] != "align" {
        return None;
    }
    let align = toks[3].parse::<u32>().ok()?;
    let ptr = toks[4].strip_prefix('%')?.trim_matches('"');
    Some((align, ptr))
}

fn parse_shl_i16_bytes(rhs: &str, len_ssa: &str) -> bool {
    let Some(rest) = rhs.strip_prefix("shl ") else {
        return false;
    };
    let mut saw_nuw = false;
    let mut rem = rest.trim_start();
    loop {
        if let Some(after) = rem.strip_prefix("nuw ") {
            if saw_nuw {
                return false;
            }
            saw_nuw = true;
            rem = after.trim_start();
        } else if let Some(after) = rem.strip_prefix("nsw ") {
            rem = after.trim_start();
        } else {
            break;
        }
    }
    if !saw_nuw {
        return false;
    }
    let Some(args) = rem.strip_prefix("i32 ") else {
        return false;
    };
    let ps = parts(args);
    let [a, b] = ps.as_slice() else {
        return false;
    };
    let src = a.trim().strip_prefix('%').map(|n| n.trim_matches('"'));
    src == Some(len_ssa) && b.trim() == "1"
}

pub(super) fn classify_clear(blocks: &[RawBlk<'_>], ptr_loads: &[(usize, String)]) -> bool {
    let names: HashSet<&str> = ptr_loads.iter().map(|(_, n)| n.as_str()).collect();
    blocks.iter().any(|blk| {
        blk.insts.iter().any(|&(_, t)| {
            is_memset_call(t)
                && crate::line::names(t).ok().is_some_and(|ns| {
                    ns.iter()
                        .any(|(sig, n)| *sig == '%' && names.contains(n.as_str()))
                })
        })
    })
}

pub(super) fn clear_keys<'a>(
    cleaned: &[(usize, &str)],
    decls: &[crate::slice_field_alias::Decl<'a>],
) -> HashSet<&'a str> {
    let blocks = split_blocks(cleaned);
    decls
        .iter()
        .filter(|d| d.mutable && classify_clear(&blocks, &d.ptr_loads))
        .map(|d| d.key)
        .collect()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn analyze_clear(
    r: &Reader,
    def_line: usize,
    blocks: &[RawBlk<'_>],
    panic_set: &HashSet<usize>,
    raw_by_line: &HashMap<usize, &str>,
    scope_lists: &HashMap<&str, Vec<&str>>,
    own_scopes: &HashSet<String>,
    other_scopes: &HashSet<String>,
    (key, l_off, cap, mutable, len_ssa, len_blk, virt): (&str, u32, u32, bool, &str, usize, usize),
    ptr_loads: &[(usize, String)],
    state: &mut ClearState,
) -> Result<u32, Error> {
    if !mutable {
        return Err(r.unsupported(
            def_line,
            format!("an `llvm.memset` into read-only field slice `%{key}`"),
        ));
    }
    if ptr_loads.len() != 1 {
        return Err(r.unsupported(
            def_line,
            format!(
                "duplicate `load ptr` for field slice `%{key}` (`%{}` and `%{}`)",
                ptr_loads[1].1, ptr_loads[0].1
            ),
        ));
    }
    let Some(bytes) = cap.checked_mul(2) else {
        return Err(r.unsupported(
            def_line,
            format!("field-slice capacity {cap} * 2 bytes for `%{key}` reaches 2^32"),
        ));
    };
    if bytes > i32::MAX as u32 {
        return Err(r.unsupported(
            def_line,
            format!("field-slice capacity {cap} * 2 bytes for `%{key}` reaches 2^31"),
        ));
    }
    if cap > MAX_CLEAR_CAP {
        return Err(r.unsupported(
            def_line,
            format!("field-slice capacity {cap} for `%{key}` exceeds clear limit {MAX_CLEAR_CAP}"),
        ));
    }
    let (base_blk, base_name) = &ptr_loads[0];
    let mut found: Option<(usize, usize, String)> = None;
    for (bi, blk) in blocks.iter().enumerate() {
        for &(ln, t) in blk.insts.iter().chain(blk.term.iter()) {
            let ns = crate::line::names(t).map_err(|e| r.unsupported(ln, e))?;
            if !ns.iter().any(|(sig, n)| *sig == '%' && n == base_name) {
                continue;
            }
            if let Some((lhs, rhs)) = t.split_once(" = ")
                && lhs.strip_prefix('%').map(|n| n.trim_matches('"')) == Some(base_name.as_str())
                && rhs.starts_with("load ptr,")
            {
                continue;
            }
            if is_memset_call(t) {
                if panic_set.contains(&bi) {
                    return Err(r.unsupported(
                        ln,
                        format!("field-slice `llvm.memset` in `%{key}` inside a panic block"),
                    ));
                }
                let Some((intr, args)) = parse_memset_call(t) else {
                    return Err(r.unsupported(
                        ln,
                        format!("malformed `llvm.memset` on i16 field slice `%{key}`"),
                    ));
                };
                if intr != "llvm.memset.p0.i32" {
                    return Err(r.unsupported(
                        ln,
                        format!("unsupported `llvm.memset` intrinsic `@{intr}` on i16 field slice `%{key}`"),
                    ));
                }
                let [dst_s, val_s, len_s, vol_s] = args.as_slice() else {
                    return Err(r.unsupported(
                        ln,
                        format!("malformed `llvm.memset` arguments on i16 field slice `%{key}`"),
                    ));
                };
                let Some((align, dst_ptr)) = parse_memset_dst(dst_s) else {
                    return Err(r.unsupported(
                        ln,
                        format!("unsupported `llvm.memset` destination `{dst_s}` on i16 field slice `%{key}`"),
                    ));
                };
                if dst_ptr != base_name {
                    return Err(r.unsupported(
                        ln,
                        format!("disallowed use of field-slice pointer `%{base_name}`"),
                    ));
                }
                if align != 2 {
                    return Err(r.unsupported(
                        ln,
                        format!(
                            "misaligned or over-aligned `llvm.memset` on i16 field slice `%{key}` (expected `align 2`)"
                        ),
                    ));
                }
                if val_s.trim() != "i8 0" {
                    return Err(r.unsupported(
                        ln,
                        format!(
                            "non-zero fill byte `{}` in `llvm.memset` on i16 field slice `%{key}`: only zero clear (`i8 0`) is supported",
                            val_s.trim()
                        ),
                    ));
                }
                if vol_s.trim() != "i1 false" {
                    return Err(r.unsupported(
                        ln,
                        format!("volatile `llvm.memset` on i16 field slice `%{key}`"),
                    ));
                }
                let Some(bytes_ssa) = len_s
                    .trim()
                    .strip_prefix("i32 ")
                    .and_then(|x| x.trim().strip_prefix('%'))
                    .map(|n| n.trim_matches('"'))
                else {
                    return Err(r.unsupported(
                        ln,
                        format!(
                            "unsupported `llvm.memset` length `{}` on i16 field slice `%{key}`",
                            len_s.trim()
                        ),
                    ));
                };
                if bytes_ssa == base_name {
                    return Err(r.unsupported(
                        ln,
                        format!("disallowed use of field-slice pointer `%{base_name}`"),
                    ));
                }
                if found.replace((bi, ln, bytes_ssa.to_string())).is_some() {
                    return Err(r.unsupported(
                        ln,
                        format!("multiple `llvm.memset` calls on i16 field slice `%{key}`"),
                    ));
                }
                continue;
            }
            return Err(r.unsupported(
                ln,
                format!(
                    "disallowed use of field-slice pointer `%{base_name}`: loaded pointer may only be cleared by one `llvm.memset.p0.i32`"
                ),
            ));
        }
    }
    let Some((ms_blk, ms_ln, bytes_ssa)) = found else {
        return Err(r.unsupported(
            def_line,
            format!("declared mutable i16 clear field slice `%{key}` has no `llvm.memset`"),
        ));
    };
    let (_, succs) = build_non_panic_cfg(blocks, panic_set);
    let empty = HashSet::new();
    if !reaches_without(&succs, ms_blk, &empty)
        || succs[ms_blk]
            .iter()
            .any(|&next| can_reach(&succs, next, ms_blk))
    {
        return Err(r.unsupported(
            ms_ln,
            format!("field-slice `llvm.memset` in `%{key}` must be reachable and outside loops"),
        ));
    }
    if !dominates(&succs, *base_blk, ms_blk) || !dominates(&succs, len_blk, ms_blk) {
        return Err(r.unsupported(
            ms_ln,
            format!(
                "field-slice `llvm.memset` in `%{key}` is not dominated by pointer and length loads"
            ),
        ));
    }
    let ms_label = blocks[ms_blk].label.as_str();
    if !ms_label.is_empty()
        && blocks.iter().any(|blk| {
            blk.insts.iter().any(|&(_, t)| {
                t.split_once(" = ").is_some_and(|(_, rhs)| {
                    rhs.starts_with("phi ") && rhs.contains(&format!(", %{ms_label} ]"))
                })
            })
        })
    {
        return Err(r.unsupported(
            ms_ln,
            format!("field-slice `llvm.memset` block `%{ms_label}` feeds a `phi`"),
        ));
    }
    let shl_def = blocks.iter().enumerate().find_map(|(bi, blk)| {
        blk.insts.iter().find_map(|&(ln, t)| {
            let (lhs, rhs) = t.split_once(" = ")?;
            let def = lhs.strip_prefix('%').map(|n| n.trim_matches('"'))?;
            (def == bytes_ssa).then_some((bi, ln, rhs))
        })
    });
    let Some((shl_blk, shl_ln, shl_rhs)) = shl_def else {
        return Err(r.unsupported(
            ms_ln,
            format!(
                "unsupported `llvm.memset` byte count `%{bytes_ssa}` on i16 field slice `%{key}`: expected `shl nuw [nsw] i32 %{len_ssa}, 1` from length at byte {l_off}"
            ),
        ));
    };
    if panic_set.contains(&shl_blk) || !dominates(&succs, shl_blk, ms_blk) {
        return Err(r.unsupported(
            shl_ln,
            format!("field-slice `llvm.memset` byte count `%{bytes_ssa}` does not dominate clear of `%{key}`"),
        ));
    }
    if !parse_shl_i16_bytes(shl_rhs, len_ssa) {
        return Err(r.unsupported(
            shl_ln,
            format!(
                "unsupported `llvm.memset` byte count `%{bytes_ssa}` on i16 field slice `%{key}`: expected `shl nuw [nsw] i32 %{len_ssa}, 1` from length at byte {l_off}"
            ),
        ));
    }
    let raw = raw_by_line.get(&ms_ln).copied().unwrap_or("");
    let Some(ms_sc) = attach_scopes(raw, "alias.scope", scope_lists) else {
        return Err(r.unsupported(
            ms_ln,
            format!(
                "missing `!alias.scope` metadata on `llvm.memset` for mutable field slice `%{key}`"
            ),
        ));
    };
    if !ms_sc.is_disjoint(own_scopes) {
        return Err(r.unsupported(
            ms_ln,
            format!(
                "overlapping `!alias.scope` between `llvm.memset` and struct header loads of field slice `%{key}`"
            ),
        ));
    }
    if !ms_sc.is_disjoint(other_scopes) {
        return Err(r.unsupported(
            ms_ln,
            format!(
                "overlapping `!alias.scope` on `llvm.memset` into mutable field slice `%{key}`"
            ),
        ));
    }
    if let Some(ms_na) = attach_scopes(raw, "noalias", scope_lists)
        && !ms_sc.is_disjoint(&ms_na)
    {
        return Err(r.unsupported(
            ms_ln,
            format!(
                "self-overlapping `!noalias` on `llvm.memset` into mutable field slice `%{key}`"
            ),
        ));
    }
    let mut existing: HashSet<String> = blocks.iter().map(|blk| blk.label.clone()).collect();
    for blk in blocks {
        for &(ln, t) in blk.insts.iter().chain(blk.term.iter()) {
            for (sig, n) in crate::line::names(t).map_err(|e| r.unsupported(ln, e))? {
                if sig == '%' {
                    existing.insert(n);
                }
            }
        }
    }
    for k in 0..cap {
        for cand in [
            format!("memset.{virt}.c{k}"),
            format!("memset.{virt}.s{k}"),
            format!("memset.{virt}.w{k}"),
            format!("memset.{virt}.j{k}"),
        ] {
            if existing.contains(&cand) {
                return Err(r.unsupported(
                    ms_ln,
                    format!("synthetic clear name collision on `%{cand}`"),
                ));
            }
        }
    }
    state.bases.insert(base_name.clone());
    state.sites.insert(
        ms_ln,
        ClearSite {
            virt,
            cap,
            bytes_ssa,
        },
    );
    state.active = true;
    Ok(bytes)
}

pub(super) fn verify_memsets_owned(
    r: &Reader,
    cleaned: &[(usize, &str)],
    clears: &ClearState,
) -> Result<(), Error> {
    for &(ln, raw) in cleaned {
        if is_memset_call(raw.trim()) && !clears.owns_line(ln) {
            return Err(r.unsupported(
                ln,
                "an `llvm.memset` outside declared mutable field slices".into(),
            ));
        }
    }
    Ok(())
}
