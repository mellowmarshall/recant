//! Panic-block setup verification and panic-call rewriting for
//! [`crate::panic_alloca`] (#631).

use crate::gate::{Cur, printed};
use crate::lex::{Tok, lex};
use crate::panic_alloca::{Alloca, RawBlock};
use crate::target::Target;
use std::collections::{HashMap, HashSet};

#[path = "panic_alloca_call.rs"]
mod call;

/// Values defined outside a candidate panic block.
#[derive(Clone, Copy)]
pub(crate) struct Outside<'a> {
    pub(crate) defs: &'a HashSet<String>,
    pub(crate) sexts: &'a HashSet<String>,
    pub(crate) half_params: &'a HashSet<String>,
}

/// Verify every instruction in a candidate panic block and return
/// `(call_line, unreach_line, rewritten_call_line, touched_alloca_indices)`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn verify_panic_block(
    lines: &[&str],
    cleaned: &[&str],
    block: &RawBlock,
    entry_allocas: &[Alloca],
    panic_allocas: &HashMap<String, usize>,
    outside: Outside<'_>,
    noreturn: &[String],
    target: Target,
) -> Option<(usize, usize, String, HashSet<usize>)> {
    let mut ptrs: HashMap<String, (usize, u64)> = panic_allocas
        .iter()
        .map(|(n, &idx)| (n.clone(), (idx, 0)))
        .collect();
    let mut ints: HashMap<String, u32> = HashMap::new();
    let mut touched: HashSet<usize> = HashSet::new();

    let non_blank: Vec<usize> = block
        .lines
        .iter()
        .copied()
        .filter(|&l| !cleaned[l].trim().is_empty())
        .collect();
    if non_blank.len() < 2 {
        return None;
    }
    let unreach_line = *non_blank.last()?;
    if cleaned[unreach_line] != "  unreachable" {
        return None;
    }
    let call_pos = non_blank[..non_blank.len() - 1]
        .iter()
        .rposition(|&l| !cleaned[l].trim().starts_with("#dbg_"))?;
    let call_line = non_blank[call_pos];

    for &l in &non_blank[..non_blank.len() - 1] {
        if l == call_line {
            continue;
        }
        let t = cleaned[l];
        if t.trim().starts_with("#dbg_") {
            if !is_valid_debug(t, target) {
                return None;
            }
            continue;
        }
        verify_setup_line(
            t,
            entry_allocas,
            panic_allocas,
            outside,
            &mut ptrs,
            &mut ints,
            &mut touched,
            target,
        )?;
    }

    let rewritten = call::verify_and_rewrite_call(
        lines[call_line],
        cleaned[call_line],
        entry_allocas,
        &ptrs,
        &ints,
        outside.defs,
        noreturn,
        &mut touched,
        target,
    )?;
    if touched.is_empty() {
        return None;
    }
    Some((call_line, unreach_line, rewritten, touched))
}

/// Verify one setup instruction inside a panic block.
#[allow(clippy::too_many_arguments)]
fn verify_setup_line(
    cleaned: &str,
    entry_allocas: &[Alloca],
    panic_allocas: &HashMap<String, usize>,
    outside: Outside<'_>,
    ptrs: &mut HashMap<String, (usize, u64)>,
    ints: &mut HashMap<String, u32>,
    touched: &mut HashSet<usize>,
    target: Target,
) -> Option<()> {
    let (ind, toks) = lex(cleaned).ok()?;
    if !ind || cleaned != printed("  ", &toks, false) {
        return None;
    }
    let non_panic_defs = outside.defs;
    if let [
        Tok::Local(def),
        Tok::Punct('='),
        Tok::Word(op),
        Tok::Word(from),
        Tok::Local(src),
        Tok::Word(to),
        Tok::Word(dst),
    ] = toks.as_slice()
        && op == "sext"
        && from == "i16"
        && to == "to"
        && dst == "i64"
    {
        if !outside.half_params.contains(src)
            || !non_panic_defs.contains(src)
            || non_panic_defs.contains(def)
            || ptrs.contains_key(def)
            || ints.contains_key(def)
        {
            return None;
        }
        ints.insert(def.clone(), 64);
        return Some(());
    }
    {
        let mut c = Cur {
            t: &toks,
            i: 0,
            target,
        };
        c.opt("tail");
        if c.w("call void")
            && (c.global_is("llvm.lifetime.start.p0") || c.global_is("llvm.lifetime.end.p0"))
            && c.p('(')
            && c.w("ptr nonnull")
        {
            let at = c.i;
            if c.local()
                && c.p(')')
                && c.end()
                && let Tok::Local(a) = &toks[at]
                && let Some(&idx) = panic_allocas.get(a)
            {
                touched.insert(idx);
                return Some(());
            }
            return None;
        }
    }
    {
        let mut c = Cur {
            t: &toks,
            i: 0,
            target,
        };
        if c.def() && c.w("getelementptr inbounds nuw i8") && c.p(',') && c.w("ptr") {
            let base_i = c.i;
            if c.local() && c.p(',') && c.index() {
                let off_i = c.i;
                if c.nat() && c.end() {
                    let (Tok::Local(def), Tok::Local(base), Tok::Int(k)) =
                        (&toks[0], &toks[base_i], &toks[off_i])
                    else {
                        return None;
                    };
                    if non_panic_defs.contains(def)
                        || ptrs.contains_key(def)
                        || ints.contains_key(def)
                    {
                        return None;
                    }
                    let &(idx, off) = ptrs.get(base)?;
                    let next = off.checked_add(k.parse::<u64>().ok()?)?;
                    if next > entry_allocas[idx].bytes {
                        return None;
                    }
                    ptrs.insert(def.clone(), (idx, next));
                    touched.insert(idx);
                    return Some(());
                }
            }
            return None;
        }
    }
    {
        let mut c = Cur {
            t: &toks,
            i: 0,
            target,
        };
        if c.def() && c.w("ptrtoint ptr") {
            let base_i = c.i;
            if c.local() && c.w("to") && c.index() && c.end() {
                let (Tok::Local(def), Tok::Local(base)) = (&toks[0], &toks[base_i]) else {
                    return None;
                };
                if non_panic_defs.contains(def) || ptrs.contains_key(def) || ints.contains_key(def)
                {
                    return None;
                }
                let &(idx, _) = ptrs.get(base)?;
                ints.insert(def.clone(), target.index_bits());
                touched.insert(idx);
                return Some(());
            }
            return None;
        }
    }
    let mut c = Cur {
        t: &toks,
        i: 0,
        target,
    };
    if !c.w("store") {
        return None;
    }
    let store_bytes: u64 = if c.w("ptr") {
        let val_i = c.i;
        if c.local() {
            let Tok::Local(v) = &toks[val_i] else {
                return None;
            };
            let &(src_idx, _) = ptrs.get(v)?;
            touched.insert(src_idx);
        } else {
            let sym = c.global_name()?;
            if !sym.starts_with("_RNvX") || !sym.ends_with("5Debug3fmt") {
                return None;
            }
        }
        u64::from(target.index_bits() / 8)
    } else {
        let w = c.ty_int().filter(|w| matches!(w, 8 | 16 | 32 | 64))?;
        let val_i = c.i;
        let address = w == target.index_bits()
            && c.attempt(|c| {
                c.w("ptrtoint")
                    && c.p('(')
                    && c.w("ptr")
                    && c.global()
                    && c.w("to")
                    && c.index()
                    && c.p(')')
            });
        if !address {
            if !c.val(w) {
                return None;
            }
            if let Tok::Local(v) = &toks[val_i] {
                let allowed = if w == 64 {
                    outside.sexts
                } else {
                    non_panic_defs
                };
                let ok = ints.get(v) == Some(&w) || allowed.contains(v);
                if !ok {
                    return None;
                }
            }
        }
        u64::from(w / 8)
    };
    if !(c.p(',') && c.w("ptr")) {
        return None;
    }
    let dst_i = c.i;
    if !(c.local() && c.p(',') && c.w("align") && c.pow2() && c.end()) {
        return None;
    }
    let Tok::Local(dst) = &toks[dst_i] else {
        return None;
    };
    let &(idx, off) = ptrs.get(dst)?;
    if off.checked_add(store_bytes)? > entry_allocas[idx].bytes {
        return None;
    }
    touched.insert(idx);
    Some(())
}

/// Collect exact `[tail] call void @llvm.lifetime.start.p0|end.p0(ptr nonnull %a)`
/// lines targeting an entry `alloca` across all blocks.
pub(crate) fn slot_lifetimes(
    cleaned: &[&str],
    blocks: &[RawBlock],
    entry_allocas: &[Alloca],
    target: Target,
) -> HashMap<usize, String> {
    blocks
        .iter()
        .flat_map(|block| &block.lines)
        .filter_map(|&line| {
            let t = cleaned[line];
            let (ind, toks) = lex(t).ok()?;
            if !ind || t != printed("  ", &toks, false) {
                return None;
            }
            let mut c = Cur {
                t: &toks,
                i: 0,
                target,
            };
            c.opt("tail");
            if !(c.w("call void")
                && (c.global_is("llvm.lifetime.start.p0") || c.global_is("llvm.lifetime.end.p0"))
                && c.p('(')
                && c.w("ptr nonnull"))
            {
                return None;
            }
            let at = c.i;
            if !(c.local() && c.p(')') && c.end()) {
                return None;
            }
            let Tok::Local(name) = &toks[at] else {
                return None;
            };
            entry_allocas
                .iter()
                .any(|slot| slot.name == *name)
                .then(|| (line, name.clone()))
        })
        .collect()
}

pub(crate) fn slot_debugs(
    cleaned: &[&str],
    blocks: &[RawBlock],
    entry_allocas: &[Alloca],
    target: Target,
) -> HashMap<usize, String> {
    blocks
        .iter()
        .skip(1)
        .flat_map(|block| &block.lines)
        .filter_map(|&line| {
            let text = cleaned[line];
            if !text.starts_with("    #dbg_declare(ptr ") || !is_valid_debug(text, target) {
                return None;
            }
            let names = crate::line::names(text).ok()?;
            let [('%', name)] = names.as_slice() else {
                return None;
            };
            entry_allocas
                .iter()
                .any(|slot| slot.name == *name)
                .then(|| (line, name.clone()))
        })
        .collect()
}

/// Check if a line is a valid `#dbg_value`/`#dbg_declare` record.
pub(crate) fn is_valid_debug(cleaned: &str, target: Target) -> bool {
    let Ok((true, toks)) = lex(cleaned) else {
        return false;
    };
    if cleaned != printed("    ", &toks, false) {
        return false;
    }
    let mut c = Cur {
        t: &toks,
        i: 0,
        target,
    };
    crate::gate_flow::debug(&mut c) && c.end()
}
