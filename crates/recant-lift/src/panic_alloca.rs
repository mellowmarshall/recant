//! Panic-path `alloca` and panic-block setup elimination (#631).
//!
//! When rustc compiles `core::cmp::Ord::clamp` (`pid::round_sat`) or a panic
//! with formatted arguments (`fft::quarter_cos_q15`), it allocates small
//! `[N x i8]` stack slots in the entry block (`%args`, `%k`, `%min1.i`,
//! `%max2.i`) solely to pack `core::fmt::Arguments` inside a guarded panic
//! block before calling `core::panicking::panic_fmt`. On every non-panicking
//! run the panic block is never entered and the slots are never observed.
//!
//! Before the gate (`crate::gate::function`) and local-array pass
//! (`crate::local::rewrite`), [`rewrite`] verifies a fixed point of:
//! - candidate panic blocks (non-entry, ending in `[tail] call void @f(...) #N`
//!   and `unreachable` for a `noreturn` `@f`, named by no `phi`, with no SSA
//!   definition used outside the block), and
//! - panic-only entry allocas (`%a = alloca [N x i8], align A` in the entry
//!   block, used in at least one verified panic block, never mentioned in any
//!   non-entry non-panic block, and in the entry block only allowed as the
//!   destination of one whole-slot scalar spill or debug records).
//!   A slot with a cold lifetime cannot have a live spill or lifetime marker.
//!
//! Inside a verified panic block, every instruction before the panic call must
//! match a strict setup allow-list (lifetime markers on panic allocas, constant
//! `i8` GEPs within a panic alloca's size, `ptrtoint` of a panic pointer to the
//! target index type, sign extension of an `i16` parameter for formatting,
//! stores whose destination is a panic pointer within bounds,
//! or valid `#dbg_*` records). Any write to a non-panic pointer fails
//! verification and leaves the function untouched so the gate/reader refuses it.
//! Dropped lines are replaced with `""` to preserve exact 1-based line numbers;
//! panic-alloca pointer arguments to the panic call are replaced with
//! `inttoptr (<index_ty> 1 to ptr)` so the call passes `gate_flow::panic`,
//! `gate_names`, and `gate_module` unchanged.

use crate::gate::{Cur, printed};
use crate::lex::{Tok, lex};
use crate::panic_alloca_check::Outside;
#[path = "panic_alloca_slots.rs"]
mod slots;
use crate::target::Target;
pub(crate) use slots::refusal;
use slots::{SelectedAllocas, select_panic_allocas};
use std::collections::{HashMap, HashSet};

/// A basic block's label and its 0-based line indices into `lines`.
pub(crate) struct RawBlock {
    pub(crate) label: String,
    pub(crate) lines: Vec<usize>,
}

/// Entry-block `alloca [N x i8], align A`.
pub(crate) struct Alloca {
    pub(crate) name: String,
    pub(crate) line: usize,
    pub(crate) bytes: u64,
}

pub(crate) struct Rewritten {
    pub(crate) lines: Vec<String>,
    pub(crate) cold_only: bool,
}

/// Rewrite panic-only entry allocas and verified panic-block setup in `lines`
/// (`lines[0]` is `define ... {`, up to `}`). Returns `None` when nothing is
/// rewritten (leaving every error to the gate and readers).
pub(crate) fn rewrite(lines: &[&str], noreturn: &[String], target: Target) -> Option<Rewritten> {
    if lines.len() < 3
        || !lines[1..].iter().any(|l| l.contains(" alloca "))
        || !lines[1..].iter().any(|l| l.contains("unreachable"))
    {
        return None;
    }
    let mut cleaned: Vec<&str> = Vec::with_capacity(lines.len());
    for raw in lines {
        cleaned.push(crate::line::text(raw).ok()?);
    }
    let blocks = split_blocks(&cleaned)?;
    if blocks.len() < 2 {
        return None;
    }
    let (params, half_params) = param_names(cleaned[0])?;
    let phi_labels = collect_phi_labels(&cleaned);
    let entry_allocas = collect_entry_allocas(&cleaned, &blocks[0], target);
    if entry_allocas.is_empty() {
        return None;
    }

    let slot_debugs =
        crate::panic_alloca_check::slot_debugs(&cleaned, &blocks, &entry_allocas, target);
    let slot_lifetimes =
        crate::panic_alloca_check::slot_lifetimes(&cleaned, &blocks, &entry_allocas, target);
    let block_info = collect_block_info(&cleaned, &blocks, &slot_debugs, &slot_lifetimes)?;
    let sext64: HashSet<String> = blocks
        .iter()
        .flat_map(|b| &b.lines)
        .filter_map(|&line| crate::line::assignment(cleaned[line].trim()))
        .filter(|(_, rhs)| {
            matches!(
                rhs.split_whitespace().collect::<Vec<_>>().as_slice(),
                ["sext", "i1" | "i8" | "i16" | "i32", _, "to", "i64"]
            )
        })
        .map(|(name, _)| name)
        .collect();

    let mut verified: HashSet<usize> = (1..blocks.len())
        .filter(|&bi| ends_with_panic(&cleaned, &blocks[bi], noreturn, target))
        .collect();
    let panic_blocks = verified.len();
    verified.retain(|&bi| {
        !blocks[bi].label.is_empty()
            && !phi_labels.contains(&blocks[bi].label)
            && !defs_escape(bi, &block_info)
    });

    let panic_allocas: HashMap<String, usize>;
    let dead_entry_stores: HashSet<usize>;
    let dead_entry_debugs: HashSet<usize>;
    let call_rewrites: HashMap<usize, (usize, usize, String)>;

    loop {
        if verified.is_empty() {
            return None;
        }
        let non_panic_defs = collect_non_panic_defs(&params, &block_info, &verified);
        let SelectedAllocas {
            allocas,
            entry_stores,
            entry_dbgs,
        } = select_panic_allocas(
            &cleaned,
            &blocks,
            &entry_allocas,
            &verified,
            &block_info,
            &params,
            &slot_lifetimes,
            target,
        );
        if allocas.is_empty() {
            return None;
        }
        let non_panic_non_alloca: HashSet<String> = non_panic_defs
            .into_iter()
            .filter(|n| !allocas.contains_key(n))
            .collect();
        let non_panic_sexts: HashSet<String> = sext64
            .intersection(&non_panic_non_alloca)
            .cloned()
            .collect();
        let mut next_verified = HashSet::new();
        let mut next_rewrites = HashMap::new();
        let mut used_allocas: HashSet<usize> = HashSet::new();
        for &bi in &verified {
            if let Some((call_line, unreach_line, rewritten_call, touched)) =
                crate::panic_alloca_check::verify_panic_block(
                    lines,
                    &cleaned,
                    &blocks[bi],
                    &entry_allocas,
                    &allocas,
                    Outside {
                        defs: &non_panic_non_alloca,
                        sexts: &non_panic_sexts,
                        half_params: &half_params,
                    },
                    noreturn,
                    target,
                )
            {
                next_verified.insert(bi);
                next_rewrites.insert(bi, (call_line, unreach_line, rewritten_call));
                used_allocas.extend(touched);
            }
        }
        let kept_allocas: HashMap<String, usize> = allocas
            .into_iter()
            .filter(|(_, idx)| used_allocas.contains(idx))
            .collect();
        if next_verified == verified && kept_allocas.len() == used_allocas.len() {
            panic_allocas = kept_allocas;
            dead_entry_stores = entry_stores
                .into_iter()
                .filter(|(_, idx)| used_allocas.contains(idx))
                .map(|(l, _)| l)
                .collect();
            dead_entry_debugs = entry_dbgs
                .into_iter()
                .filter(|(_, idxs)| idxs.iter().any(|idx| used_allocas.contains(idx)))
                .map(|(l, _)| l)
                .collect();
            call_rewrites = next_rewrites;
            break;
        }
        verified = next_verified;
    }

    if verified.is_empty() || panic_allocas.is_empty() {
        return None;
    }

    let cold_only = dead_entry_stores.is_empty() && verified.len() == panic_blocks;
    let mut out: Vec<String> = lines.iter().map(|l| (*l).to_string()).collect();
    for &idx in panic_allocas.values() {
        out[entry_allocas[idx].line].clear();
    }
    for l in dead_entry_stores.into_iter().chain(dead_entry_debugs) {
        out[l].clear();
    }
    for (line, name) in slot_debugs.into_iter().chain(slot_lifetimes) {
        if panic_allocas.contains_key(&name) {
            out[line].clear();
        }
    }
    for &bi in &verified {
        let Some((keep_call, keep_unreach, rw)) = call_rewrites.get(&bi) else {
            continue;
        };
        for &l in &blocks[bi].lines {
            if l == *keep_call {
                out[l] = rw.clone();
            } else if l != *keep_unreach && !cleaned[l].trim().is_empty() {
                out[l].clear();
            }
        }
    }
    Some(Rewritten {
        lines: out,
        cold_only,
    })
}

/// Split body lines (`1..lines.len()`) into basic blocks, stopping at `}`.
fn split_blocks(cleaned: &[&str]) -> Option<Vec<RawBlock>> {
    let mut blocks: Vec<RawBlock> = Vec::new();
    for (i, &t) in cleaned.iter().enumerate().skip(1) {
        if t == "}" {
            break;
        }
        if t.trim().is_empty() {
            if let Some(b) = blocks.last_mut() {
                b.lines.push(i);
            }
            continue;
        }
        if !t.starts_with(' ') {
            let label = t.strip_suffix(':')?.trim_matches('"').to_string();
            blocks.push(RawBlock {
                label,
                lines: Vec::new(),
            });
        } else {
            if blocks.is_empty() {
                blocks.push(RawBlock {
                    label: String::new(),
                    lines: Vec::new(),
                });
            }
            blocks.last_mut()?.lines.push(i);
        }
    }
    Some(blocks)
}

/// Extract all parameter names and the subset with type i16.
fn param_names(def: &str) -> Option<(HashSet<String>, HashSet<String>)> {
    let (_, signature) = def.split_once('@')?;
    let (inner, _) = crate::parse::group(signature, signature.find('(')?)?;
    let mut all = HashSet::new();
    let mut halves = HashSet::new();
    for arg in crate::parse::parts(inner) {
        if let Some(('%', name)) = crate::line::operand(arg) {
            if arg.starts_with("i16 ") {
                halves.insert(name.clone());
            }
            all.insert(name);
        }
    }
    Some((all, halves))
}

/// Collect every block label named by a `phi` instruction anywhere in the body.
fn collect_phi_labels(cleaned: &[&str]) -> HashSet<String> {
    let mut out = HashSet::new();
    for &t in cleaned.iter().skip(1) {
        let trimmed = t.trim();
        let Some((_, rhs)) = crate::line::assignment(trimmed) else {
            continue;
        };
        let Some(rest) = rhs.strip_prefix("phi ") else {
            continue;
        };
        let Some(open) = rest.find('[') else {
            continue;
        };
        for part in crate::parse::parts(&rest[open..]) {
            let inner = part.trim_start_matches('[').trim_end_matches(']');
            if let Some((_, lbl)) = inner.rsplit_once(',')
                && let Some(name) = lbl.trim().strip_prefix('%')
            {
                out.insert(name.trim_matches('"').to_string());
            }
        }
    }
    out
}

struct BlockInfo {
    defs: HashSet<String>,
    uses: HashSet<String>,
}

/// Collect SSA defs and local uses per block (excluding `#dbg_*` from defs).
fn collect_block_info(
    cleaned: &[&str],
    blocks: &[RawBlock],
    slot_debugs: &HashMap<usize, String>,
    slot_lifetimes: &HashMap<usize, String>,
) -> Option<Vec<BlockInfo>> {
    let mut out = Vec::with_capacity(blocks.len());
    for b in blocks {
        let (mut defs, mut uses) = (HashSet::new(), HashSet::new());
        for &l in &b.lines {
            let t = cleaned[l].trim();
            if t.is_empty() || slot_debugs.contains_key(&l) || slot_lifetimes.contains_key(&l) {
                continue;
            }
            if let Some((def, rhs)) = crate::line::assignment(t) {
                defs.insert(def);
                for (sigil, n) in crate::line::names(rhs).ok()? {
                    if sigil == '%' {
                        uses.insert(n);
                    }
                }
            } else {
                for (sigil, n) in crate::line::names(t).ok()? {
                    if sigil == '%' {
                        uses.insert(n);
                    }
                }
            }
        }
        out.push(BlockInfo { defs, uses });
    }
    Some(out)
}

fn defs_escape(bi: usize, info: &[BlockInfo]) -> bool {
    info.iter()
        .enumerate()
        .any(|(other, b)| other != bi && info[bi].defs.iter().any(|d| b.uses.contains(d)))
}

fn collect_non_panic_defs(
    params: &HashSet<String>,
    info: &[BlockInfo],
    verified: &HashSet<usize>,
) -> HashSet<String> {
    let mut defs = params.clone();
    for (bi, b) in info.iter().enumerate() {
        if !verified.contains(&bi) {
            defs.extend(b.defs.iter().cloned());
        }
    }
    defs
}

/// Parse `%v = alloca [N x i8], align A` (exact LLVM printed format).
fn parse_alloca(cleaned: &str, target: Target) -> Option<(String, u64)> {
    let (ind, toks) = lex(cleaned).ok()?;
    if !ind || cleaned != printed("  ", &toks, false) {
        return None;
    }
    let mut c = Cur {
        t: &toks,
        i: 0,
        target,
    };
    if !(c.def()
        && c.w("alloca")
        && c.p('[')
        && c.nat()
        && c.w("x i8")
        && c.p(']')
        && c.p(',')
        && c.w("align")
        && c.pow2()
        && c.end())
    {
        return None;
    }
    let name = match &toks[0] {
        Tok::Local(n) => n.clone(),
        _ => return None,
    };
    let bytes = match &toks[4] {
        Tok::Int(n) => n.parse::<u64>().ok()?,
        _ => return None,
    };
    Some((name, bytes))
}

fn collect_entry_allocas(cleaned: &[&str], entry: &RawBlock, target: Target) -> Vec<Alloca> {
    let mut out = Vec::new();
    for &l in &entry.lines {
        if let Some((name, bytes)) = parse_alloca(cleaned[l], target) {
            out.push(Alloca {
                name,
                line: l,
                bytes,
            });
        }
    }
    out
}

/// Check if a non-entry block ends with `[tail] call void @<noreturn>(...) #N`
/// followed by `unreachable` (ignoring blank lines and `#dbg_*` between them).
fn ends_with_panic(
    cleaned: &[&str],
    block: &RawBlock,
    noreturn: &[String],
    target: Target,
) -> bool {
    let code: Vec<usize> = block
        .lines
        .iter()
        .copied()
        .filter(|&l| {
            let t = cleaned[l].trim();
            !t.is_empty() && !t.starts_with("#dbg_")
        })
        .collect();
    if code.len() < 2 {
        return false;
    }
    let call_line = cleaned[code[code.len() - 2]];
    let unreach_line = cleaned[code[code.len() - 1]];
    if unreach_line != "  unreachable" {
        return false;
    }
    let Ok((true, toks)) = lex(call_line) else {
        return false;
    };
    if call_line != printed("  ", &toks, false) {
        return false;
    }
    let mut c = Cur {
        t: &toks,
        i: 0,
        target,
    };
    c.opt("tail");
    if !c.w("call void") {
        return false;
    }
    matches!(c.global_name(), Some(cal) if noreturn.iter().any(|n| n == &cal))
}
