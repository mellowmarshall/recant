use super::{Alloca, BlockInfo, RawBlock};
use crate::gate::{Cur, printed};
use crate::lex::{Tok, lex};
use crate::panic_alloca_check::is_valid_debug;
use crate::target::Target;
use std::collections::{HashMap, HashSet};

/// Recognize a single whole-slot scalar spill in the entry block.
/// `store iK <val>, ptr %a, align A` where `K ∈ {8, 16, 32, 64}`.
fn parse_entry_store(
    cleaned: &str,
    defined_so_far: &HashSet<String>,
    alloca_map: &HashMap<String, usize>,
    allocas: &[Alloca],
    target: Target,
) -> Option<usize> {
    let (ind, toks) = lex(cleaned).ok()?;
    if !ind || cleaned != printed("  ", &toks, false) {
        return None;
    }
    let mut c = Cur {
        t: &toks,
        i: 0,
        target,
    };
    if !c.w("store") {
        return None;
    }
    let w = c.ty_int().filter(|w| matches!(w, 8 | 16 | 32 | 64))?;
    let val_idx = c.i;
    if !(c.val(w) && c.p(',') && c.w("ptr")) {
        return None;
    }
    let dst_idx = c.i;
    if !(c.local() && c.p(',') && c.w("align") && c.pow2() && c.end()) {
        return None;
    }
    if !matches!(&toks[val_idx], Tok::Local(v) if defined_so_far.contains(v)) {
        return None;
    }
    let Tok::Local(dst) = &toks[dst_idx] else {
        return None;
    };
    let &aidx = alloca_map.get(dst)?;
    if u64::from(w / 8) != allocas[aidx].bytes {
        return None;
    }
    Some(aidx)
}

pub(super) struct SelectedAllocas {
    pub(super) allocas: HashMap<String, usize>,
    pub(super) entry_stores: Vec<(usize, usize)>,
    pub(super) entry_dbgs: Vec<(usize, Vec<usize>)>,
}

/// Determine which entry allocas are strictly panic-only given `verified`.
#[allow(clippy::too_many_arguments)]
pub(super) fn select_panic_allocas(
    cleaned: &[&str],
    blocks: &[RawBlock],
    entry_allocas: &[Alloca],
    verified: &HashSet<usize>,
    info: &[BlockInfo],
    params: &HashSet<String>,
    slot_lifetimes: &HashMap<usize, String>,
    target: Target,
) -> SelectedAllocas {
    let mut candidates: HashMap<String, usize> = entry_allocas
        .iter()
        .enumerate()
        .map(|(i, a)| (a.name.clone(), i))
        .collect();
    for (bi, b) in info.iter().enumerate().skip(1) {
        if !verified.contains(&bi) {
            candidates.retain(|name, _| !b.uses.contains(name));
        }
    }
    candidates.retain(|name, _| verified.iter().any(|&bi| info[bi].uses.contains(name)));

    let cold_slots: HashSet<_> = verified
        .iter()
        .flat_map(|&bi| &blocks[bi].lines)
        .filter_map(|line| slot_lifetimes.get(line))
        .collect();
    for (bi, block) in blocks.iter().enumerate() {
        if !verified.contains(&bi) {
            for name in block
                .lines
                .iter()
                .filter_map(|line| slot_lifetimes.get(line))
            {
                if cold_slots.contains(name) {
                    candidates.remove(name);
                }
            }
        }
    }
    let mut defined_so_far = params.clone();
    let mut entry_stores: Vec<(usize, usize)> = Vec::new();
    let mut entry_dbgs: Vec<(usize, Vec<usize>)> = Vec::new();
    let alloca_lines: HashSet<usize> = entry_allocas.iter().map(|a| a.line).collect();

    for &l in &blocks[0].lines {
        let t = cleaned[l];
        let trimmed = t.trim();
        if trimmed.is_empty() || alloca_lines.contains(&l) || slot_lifetimes.contains_key(&l) {
            continue;
        }
        if trimmed.starts_with("#dbg_") {
            let refs: Vec<usize> = crate::line::names(trimmed)
                .unwrap_or_default()
                .into_iter()
                .filter_map(|(s, n)| (s == '%').then(|| candidates.get(&n).copied()).flatten())
                .collect();
            if !refs.is_empty() {
                if is_valid_debug(t, target) {
                    entry_dbgs.push((l, refs));
                } else {
                    for idx in refs {
                        candidates.remove(&entry_allocas[idx].name);
                    }
                }
            }
            continue;
        }
        if let Some(aidx) =
            parse_entry_store(t, &defined_so_far, &candidates, entry_allocas, target)
        {
            let name = &entry_allocas[aidx].name;
            if cold_slots.contains(name) || entry_stores.iter().any(|&(_, idx)| idx == aidx) {
                candidates.remove(name);
            } else {
                entry_stores.push((l, aidx));
            }
            continue;
        }
        if let Ok(names) = crate::line::names(trimmed) {
            for (sigil, n) in names {
                if sigil == '%' {
                    candidates.remove(&n);
                }
            }
        }
        if let Some((def, _)) = crate::line::assignment(trimmed) {
            defined_so_far.insert(def);
        }
    }
    entry_stores.retain(|(_, idx)| candidates.contains_key(&entry_allocas[*idx].name));
    entry_dbgs.retain(|(_, idxs)| {
        idxs.iter()
            .all(|idx| candidates.contains_key(&entry_allocas[*idx].name))
    });
    SelectedAllocas {
        allocas: candidates,
        entry_stores,
        entry_dbgs,
    }
}

/// Explain a failed setup match without changing the gate's original error.
/// The gate usually stops at a later pointer store or conversion.
pub(crate) fn refusal(lines: &[&str], noreturn: &[String], target: Target) -> Option<String> {
    if !lines.iter().any(|l| l.contains(" alloca "))
        || !lines.iter().any(|l| l.contains("unreachable"))
    {
        return None;
    }
    let clean = lines
        .iter()
        .map(|l| crate::line::text(l))
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    let blocks = super::split_blocks(&clean)?;
    let slots = super::collect_entry_allocas(&clean, blocks.first()?, target);
    let cold: HashSet<_> = (1..blocks.len())
        .filter(|&i| super::ends_with_panic(&clean, &blocks[i], noreturn, target))
        .collect();
    let debug = crate::panic_alloca_check::slot_debugs(&clean, &blocks, &slots, target);
    let lifetimes = crate::panic_alloca_check::slot_lifetimes(&clean, &blocks, &slots, target);
    let info = super::collect_block_info(&clean, &blocks, &debug, &lifetimes)?;
    let (params, _) = super::param_names(clean[0])?;
    let selected = select_panic_allocas(
        &clean, &blocks, &slots, &cold, &info, &params, &lifetimes, target,
    );
    for slot in slots {
        if !selected.allocas.contains_key(&slot.name)
            && cold.iter().any(|&i| info[i].uses.contains(&slot.name))
        {
            return Some(format!("panic alloca `%{}` used on a live path", slot.name));
        }
    }
    let mut stored = HashSet::new();
    for i in cold {
        for &line in &blocks[i].lines {
            let t = clean[line].trim();
            if t.starts_with("store i64 %")
                && let Some(('%', name)) = crate::line::names(t).ok()?.into_iter().next()
            {
                stored.insert(name);
            }
        }
    }
    for line in clean {
        if let Some((v, rhs)) = crate::line::assignment(line)
            && stored.contains(v.as_str())
            && rhs.starts_with("zext i16 ")
            && rhs.ends_with(" to i64")
        {
            return Some(format!(
                "panic argument `%{v}` uses `zext i16`, expected `sext i16`"
            ));
        }
    }
    None
}
