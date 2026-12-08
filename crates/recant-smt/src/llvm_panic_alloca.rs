//! Checker-side panic-path `alloca` and panic-block setup elimination (#631),
//! written independently from `recant_lift::panic_alloca`. Trusted code, run
//! before `crate::llvm_gate::function` and `crate::llvm_alloca::rewrite`.
//!
//! Eliminates entry-block `[N x i8]` stack slots that exist strictly to format
//! arguments inside guarded panic blocks (`core::panicking::panic_fmt`) and the
//! verified setup instructions inside those panic blocks. Dropped lines become
//! `""` so 1-based line numbers are preserved; panic-alloca pointer arguments in
//! the panic call become `inttoptr (<usize> 1 to ptr)` so `llvm_gate_flow`,
//! `llvm_gate_names`, and `llvm_gate_module` validate the remaining IR unchanged.

use crate::llvm_gate::{def, int_of, lit, llvm_printed, local, nat, one, opt, pow2, whole, width};
use crate::llvm_lex::tokens;
use crate::llvm_target::Target;
use std::collections::{BTreeMap, BTreeSet};

/// One basic block in the function's slice `lines`.
pub(crate) struct Blk {
    pub(crate) label: String,
    pub(crate) lines: Vec<usize>,
}

/// One entry-block `[N x i8]` stack slot.
pub(crate) struct Slot {
    pub(crate) name: String,
    pub(crate) line: usize,
    pub(crate) bytes: u64,
}

/// Rewrite panic-only entry allocas and verified panic-block setup in `lines`
/// (`lines[0]` is `define ... {`, up to `}`). Returns `None` if nothing is
/// rewritten (leaving every error to `llvm_gate` and `llvm_ir`).
pub(crate) fn rewrite(lines: &[&str], noreturn: &[String], target: Target) -> Option<Vec<String>> {
    if lines.len() < 3
        || !lines[1..].iter().any(|l| l.contains(" alloca "))
        || !lines[1..].iter().any(|l| l.contains("unreachable"))
    {
        return None;
    }
    let clean: Vec<&str> = lines
        .iter()
        .map(|raw| crate::llvm_tail::text(raw).ok())
        .collect::<Option<Vec<_>>>()?;
    let blocks = partition_blocks(&clean)?;
    if blocks.len() < 2 {
        return None;
    }
    let params = header_params(clean[0])?;
    let phi_targets = phi_block_refs(&clean);
    let slots = entry_slots(&clean, &blocks[0]);
    if slots.is_empty() {
        return None;
    }

    let debug_slots: BTreeMap<usize, &str> = blocks
        .iter()
        .skip(1)
        .flat_map(|block| &block.lines)
        .filter_map(|&line| {
            let text = clean[line];
            let decl = text.strip_prefix("    #dbg_declare(ptr ")?;
            let (value, _) = decl.split_once(',')?;
            let name = value.strip_prefix('%')?.trim_matches('"');
            (slots.iter().any(|slot| slot.name == name) && is_debug_record(text, target))
                .then_some((line, name))
        })
        .collect();
    let slot_lifetimes = crate::llvm_panic_alloca_check::slot_lifetimes(&clean, &blocks, &slots);
    let summary = summarize_blocks(&clean, &blocks, &debug_slots, &slot_lifetimes)?;
    let sext64: BTreeSet<String> = blocks
        .iter()
        .flat_map(|b| &b.lines)
        .filter_map(|&line| crate::llvm_tail::assigned(clean[line].trim()))
        .filter_map(|(name, rhs)| {
            let mut words = rhs.split_whitespace();
            (words.next() == Some("sext")
                && matches!(words.next(), Some("i1" | "i8" | "i16" | "i32"))
                && words.nth(1) == Some("to")
                && words.next() == Some("i64")
                && words.next().is_none())
            .then_some(name)
        })
        .collect();

    let mut active: BTreeSet<usize> = (1..blocks.len())
        .filter(|&bi| {
            !blocks[bi].label.is_empty()
                && !phi_targets.contains(&blocks[bi].label)
                && !escapes_block(bi, &summary)
                && has_panic_tail(&clean, &blocks[bi], noreturn)
        })
        .collect();
    if active.is_empty() {
        return None;
    }

    let final_slots: BTreeMap<String, usize>;
    let drop_entry_stores: BTreeSet<usize>;
    let drop_entry_debugs: BTreeSet<usize>;
    let rewrites: BTreeMap<usize, (usize, usize, String)>;

    loop {
        if active.is_empty() {
            return None;
        }
        let PanicSlots {
            slots: slot_map,
            stores: entry_stores,
            dbgs: entry_dbgs,
        } = find_panic_slots(
            &clean,
            &blocks,
            &slots,
            &active,
            &summary,
            &params,
            &slot_lifetimes,
            target,
        );
        if slot_map.is_empty() {
            return None;
        }
        let mut outside_defs = params.clone();
        for (bi, s) in summary.iter().enumerate() {
            if !active.contains(&bi) {
                for d in &s.defs {
                    if !slot_map.contains_key(d) {
                        outside_defs.insert(d.clone());
                    }
                }
            }
        }
        let non_panic_sexts: BTreeSet<String> =
            sext64.intersection(&outside_defs).cloned().collect();
        let mut next_active = BTreeSet::new();
        let mut next_rewrites = BTreeMap::new();
        let mut touched_slots = BTreeSet::new();
        for &bi in &active {
            if let Some((call_l, unreach_l, rw, used)) =
                crate::llvm_panic_alloca_check::check_panic_block(
                    lines,
                    &clean,
                    &blocks[bi],
                    &slots,
                    &slot_map,
                    (&outside_defs, &non_panic_sexts),
                    noreturn,
                    target,
                )
            {
                next_active.insert(bi);
                next_rewrites.insert(bi, (call_l, unreach_l, rw));
                touched_slots.extend(used);
            }
        }
        let kept: BTreeMap<String, usize> = slot_map
            .into_iter()
            .filter(|(_, idx)| touched_slots.contains(idx))
            .collect();
        if next_active == active && kept.len() == touched_slots.len() {
            final_slots = kept;
            drop_entry_stores = entry_stores
                .into_iter()
                .filter(|(_, idx)| touched_slots.contains(idx))
                .map(|(l, _)| l)
                .collect();
            drop_entry_debugs = entry_dbgs
                .into_iter()
                .filter(|(_, idxs)| idxs.iter().any(|i| touched_slots.contains(i)))
                .map(|(l, _)| l)
                .collect();
            rewrites = next_rewrites;
            break;
        }
        active = next_active;
    }

    if active.is_empty() || final_slots.is_empty() {
        return None;
    }

    let mut out: Vec<String> = lines.iter().map(|l| (*l).to_string()).collect();
    for &idx in final_slots.values() {
        out[slots[idx].line].clear();
    }
    for l in drop_entry_stores.into_iter().chain(drop_entry_debugs) {
        out[l].clear();
    }
    for (line, name) in debug_slots {
        if final_slots.contains_key(name) {
            out[line].clear();
        }
    }
    for (line, name) in slot_lifetimes {
        if final_slots.contains_key(&name) {
            out[line].clear();
        }
    }
    for (&bi, (call_l, unreach_l, rw)) in &rewrites {
        for &l in &blocks[bi].lines {
            if l == *call_l {
                out[l] = rw.clone();
            } else if l != *unreach_l && !clean[l].trim().is_empty() {
                out[l].clear();
            }
        }
    }
    Some(out)
}

fn partition_blocks(clean: &[&str]) -> Option<Vec<Blk>> {
    let mut blks: Vec<Blk> = Vec::new();
    for (i, &t) in clean.iter().enumerate().skip(1) {
        if t == "}" {
            break;
        }
        if t.trim().is_empty() {
            if let Some(b) = blks.last_mut() {
                b.lines.push(i);
            }
            continue;
        }
        if !t.starts_with(char::is_whitespace) {
            let label = t.strip_suffix(':')?.trim_matches('"').to_string();
            blks.push(Blk {
                label,
                lines: Vec::new(),
            });
        } else {
            if blks.is_empty() {
                blks.push(Blk {
                    label: String::new(),
                    lines: Vec::new(),
                });
            }
            blks.last_mut()?.lines.push(i);
        }
    }
    Some(blks)
}

fn header_params(def: &str) -> Option<BTreeSet<String>> {
    let open = def.find('(')?;
    let inner = crate::llvm_ir::parens(def, open).ok()?;
    let mut set = BTreeSet::new();
    for (sigil, name) in crate::llvm_tail::names(inner).ok()? {
        if sigil == '%' {
            set.insert(name);
        }
    }
    Some(set)
}

fn phi_block_refs(clean: &[&str]) -> BTreeSet<String> {
    let mut refs = BTreeSet::new();
    for &t in clean.iter().skip(1) {
        let Some((_, rhs)) = crate::llvm_tail::assigned(t.trim()) else {
            continue;
        };
        let Some(rest) = rhs.strip_prefix("phi ") else {
            continue;
        };
        let Some(open) = rest.find('[') else {
            continue;
        };
        for item in crate::llvm_ir::split_top(&rest[open..]) {
            let inner = item.trim().trim_start_matches('[').trim_end_matches(']');
            if let Some((_, lbl)) = inner.rsplit_once(',')
                && let Some(n) = lbl.trim().strip_prefix('%')
            {
                refs.insert(n.trim_matches('"').to_string());
            }
        }
    }
    refs
}

struct BlkSummary {
    defs: BTreeSet<String>,
    uses: BTreeSet<String>,
}

fn summarize_blocks(
    clean: &[&str],
    blocks: &[Blk],
    debug_slots: &BTreeMap<usize, &str>,
    slot_lifetimes: &BTreeMap<usize, String>,
) -> Option<Vec<BlkSummary>> {
    let mut out = Vec::with_capacity(blocks.len());
    for b in blocks {
        let (mut defs, mut uses) = (BTreeSet::new(), BTreeSet::new());
        for &l in &b.lines {
            let t = clean[l].trim();
            if t.is_empty() || debug_slots.contains_key(&l) || slot_lifetimes.contains_key(&l) {
                continue;
            }
            if let Some((d, rhs)) = crate::llvm_tail::assigned(t) {
                defs.insert(d);
                for (sigil, n) in crate::llvm_tail::names(rhs).ok()? {
                    if sigil == '%' {
                        uses.insert(n);
                    }
                }
            } else {
                for (sigil, n) in crate::llvm_tail::names(t).ok()? {
                    if sigil == '%' {
                        uses.insert(n);
                    }
                }
            }
        }
        out.push(BlkSummary { defs, uses });
    }
    Some(out)
}

fn escapes_block(bi: usize, summary: &[BlkSummary]) -> bool {
    summary
        .iter()
        .enumerate()
        .any(|(other, s)| other != bi && summary[bi].defs.iter().any(|d| s.uses.contains(d)))
}

/// Tokenize an indented instruction line and check exact LLVM printing.
pub(crate) fn lex_indented(clean: &str, record: bool) -> Option<Vec<String>> {
    let (ind, toks) = tokens(clean).ok()?;
    if !ind {
        return None;
    }
    let words: Vec<&str> = toks.iter().map(|t| t.0.as_str()).collect();
    if llvm_printed(true, record, &words, false) != clean {
        return None;
    }
    Some(toks.into_iter().map(|t| t.0).collect())
}

pub(crate) fn strip_local(tok: &str) -> Option<String> {
    tok.strip_prefix('%')
        .map(|s| s.trim_matches('"').to_string())
}

fn parse_slot(clean: &str) -> Option<(String, u64)> {
    let toks = lex_indented(clean, false)?;
    let w: Vec<&str> = toks.iter().map(String::as_str).collect();
    let rest = lit(def(&w)?, "alloca [")?;
    let (n, rest) = rest.split_first()?;
    if !nat(n) {
        return None;
    }
    let rest = lit(rest, "x i8 ] , align")?;
    if !whole(one(rest, pow2)) {
        return None;
    }
    Some((strip_local(w[0])?, n.parse::<u64>().ok()?))
}

fn entry_slots(clean: &[&str], entry: &Blk) -> Vec<Slot> {
    let mut out = Vec::new();
    for &l in &entry.lines {
        if let Some((name, bytes)) = parse_slot(clean[l]) {
            out.push(Slot {
                name,
                line: l,
                bytes,
            });
        }
    }
    out
}

fn has_panic_tail(clean: &[&str], blk: &Blk, noreturn: &[String]) -> bool {
    let code: Vec<usize> = blk
        .lines
        .iter()
        .copied()
        .filter(|&l| {
            let t = clean[l].trim();
            !t.is_empty() && !t.starts_with("#dbg_")
        })
        .collect();
    if code.len() < 2 || clean[code[code.len() - 1]] != "  unreachable" {
        return false;
    }
    let Some(toks) = lex_indented(clean[code[code.len() - 2]], false) else {
        return false;
    };
    let w: Vec<&str> = toks.iter().map(String::as_str).collect();
    let Some(after) = lit(opt(&w, "tail"), "call void") else {
        return false;
    };
    let Some((callee, _)) = after.split_first() else {
        return false;
    };
    callee
        .strip_prefix('@')
        .is_some_and(|c| noreturn.iter().any(|n| n == c))
}

pub(crate) fn is_debug_record(clean: &str, target: Target) -> bool {
    let Some(toks) = lex_indented(clean, true) else {
        return false;
    };
    let w: Vec<&str> = toks.iter().map(String::as_str).collect();
    crate::llvm_gate_flow::debug(&w, target)
}

fn entry_dead_store(
    clean: &str,
    defined: &BTreeSet<String>,
    slot_map: &BTreeMap<String, usize>,
    slots: &[Slot],
) -> Option<usize> {
    let toks = lex_indented(clean, false)?;
    let w: Vec<&str> = toks.iter().map(String::as_str).collect();
    let rest = lit(&w, "store")?;
    let (bw, rest) = width(rest)?;
    if !matches!(bw, 8 | 16 | 32 | 64) {
        return None;
    }
    let (val, rest) = rest.split_first()?;
    if local(val) {
        let v = strip_local(val)?;
        if !defined.contains(&v) || slot_map.contains_key(&v) {
            return None;
        }
    } else if !int_of(val, bw) {
        return None;
    }
    let rest = lit(rest, ", ptr")?;
    let (dst, rest) = rest.split_first()?;
    if !whole(one(lit(rest, ", align")?, pow2)) {
        return None;
    }
    let dst_name = strip_local(dst)?;
    let &idx = slot_map.get(&dst_name)?;
    if u64::from(bw / 8) > slots[idx].bytes {
        return None;
    }
    Some(idx)
}

struct PanicSlots {
    slots: BTreeMap<String, usize>,
    stores: Vec<(usize, usize)>,
    dbgs: Vec<(usize, Vec<usize>)>,
}

#[allow(clippy::too_many_arguments)]
fn find_panic_slots(
    clean: &[&str],
    blocks: &[Blk],
    slots: &[Slot],
    active: &BTreeSet<usize>,
    summary: &[BlkSummary],
    params: &BTreeSet<String>,
    slot_lifetimes: &BTreeMap<usize, String>,
    target: Target,
) -> PanicSlots {
    let mut map: BTreeMap<String, usize> = slots
        .iter()
        .enumerate()
        .map(|(i, s)| (s.name.clone(), i))
        .collect();
    for (bi, s) in summary.iter().enumerate().skip(1) {
        if !active.contains(&bi) {
            map.retain(|name, _| !s.uses.contains(name));
        }
    }
    map.retain(|name, _| active.iter().any(|&bi| summary[bi].uses.contains(name)));

    let slot_lines: BTreeSet<usize> = slots.iter().map(|s| s.line).collect();
    let mut defined = params.clone();
    let mut dead_stores = Vec::new();
    let mut dead_dbgs = Vec::new();

    for &l in &blocks[0].lines {
        let t = clean[l];
        let trimmed = t.trim();
        if trimmed.is_empty() || slot_lines.contains(&l) || slot_lifetimes.contains_key(&l) {
            continue;
        }
        if trimmed.starts_with("#dbg_") {
            let refs: Vec<usize> = crate::llvm_tail::names(trimmed)
                .unwrap_or_default()
                .into_iter()
                .filter_map(|(s, n)| (s == '%').then(|| map.get(&n).copied()).flatten())
                .collect();
            if !refs.is_empty() {
                if is_debug_record(t, target) {
                    dead_dbgs.push((l, refs));
                } else {
                    for idx in refs {
                        map.remove(&slots[idx].name);
                    }
                }
            }
            continue;
        }
        if let Some(idx) = entry_dead_store(t, &defined, &map, slots) {
            dead_stores.push((l, idx));
            continue;
        }
        if let Ok(ns) = crate::llvm_tail::names(trimmed) {
            for (sigil, n) in ns {
                if sigil == '%' {
                    map.remove(&n);
                }
            }
        }
        if let Some((d, _)) = crate::llvm_tail::assigned(trimmed) {
            defined.insert(d);
        }
    }
    dead_stores.retain(|(_, idx)| map.contains_key(&slots[*idx].name));
    dead_dbgs.retain(|(_, idxs)| idxs.iter().all(|idx| map.contains_key(&slots[*idx].name)));
    PanicSlots {
        slots: map,
        stores: dead_stores,
        dbgs: dead_dbgs,
    }
}
