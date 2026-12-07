//! Checker-side panic-block setup verification and panic-call rewriting
//! for [`crate::llvm_panic_alloca`] (#631).

use crate::llvm_gate::{
    def, global, group, int_of, lit, llvm_printed, local, nat, one, opt, pow2, whole, width,
};
use crate::llvm_panic_alloca::{Blk, Slot};
use crate::llvm_target::Target;
use std::collections::{BTreeMap, BTreeSet};

#[allow(clippy::too_many_arguments)]
pub(crate) fn check_panic_block(
    lines: &[&str],
    clean: &[&str],
    blk: &Blk,
    slots: &[Slot],
    slot_map: &BTreeMap<String, usize>,
    outside: (&BTreeSet<String>, &BTreeSet<String>),
    noreturn: &[String],
    target: Target,
) -> Option<(usize, usize, String, BTreeSet<usize>)> {
    let mut ptrs: BTreeMap<String, (usize, u64)> = slot_map
        .iter()
        .map(|(n, &idx)| (n.clone(), (idx, 0)))
        .collect();
    let mut ints: BTreeMap<String, u32> = BTreeMap::new();
    let mut touched = BTreeSet::new();

    let non_blank: Vec<usize> = blk
        .lines
        .iter()
        .copied()
        .filter(|&l| !clean[l].trim().is_empty())
        .collect();
    if non_blank.len() < 2 {
        return None;
    }
    let unreach_l = *non_blank.last()?;
    if clean[unreach_l] != "  unreachable" {
        return None;
    }
    let call_pos = non_blank[..non_blank.len() - 1]
        .iter()
        .rposition(|&l| !clean[l].trim().starts_with("#dbg_"))?;
    let call_l = non_blank[call_pos];

    for &l in &non_blank[..non_blank.len() - 1] {
        if l == call_l {
            continue;
        }
        let t = clean[l];
        if t.trim().starts_with("#dbg_") {
            if !crate::llvm_panic_alloca::is_debug_record(t, target) {
                return None;
            }
            continue;
        }
        check_setup_inst(
            t,
            slots,
            slot_map,
            outside,
            &mut ptrs,
            &mut ints,
            &mut touched,
            target,
        )?;
    }

    let rw = check_and_rewrite_call(
        lines[call_l],
        clean[call_l],
        slots,
        &ptrs,
        &ints,
        outside.0,
        noreturn,
        &mut touched,
        target,
    )?;
    if touched.is_empty() {
        return None;
    }
    Some((call_l, unreach_l, rw, touched))
}

#[allow(clippy::too_many_arguments)]
fn check_setup_inst(
    clean: &str,
    slots: &[Slot],
    slot_map: &BTreeMap<String, usize>,
    (outside_defs, entry_sexts): (&BTreeSet<String>, &BTreeSet<String>),
    ptrs: &mut BTreeMap<String, (usize, u64)>,
    ints: &mut BTreeMap<String, u32>,
    touched: &mut BTreeSet<usize>,
    target: Target,
) -> Option<()> {
    let toks = crate::llvm_panic_alloca::lex_indented(clean, false)?;
    let w: Vec<&str> = toks.iter().map(String::as_str).collect();
    let ix_ty = target.usize_type();
    let ix_bits = target.bits();

    // 1. `[tail] call void @llvm.lifetime.start.p0|end.p0(ptr nonnull %a)`
    if let Some(after) = lit(opt(&w, "tail"), "call void")
        && let Some(after) = lit(after, "@llvm.lifetime.start.p0 ( ptr nonnull")
            .or_else(|| lit(after, "@llvm.lifetime.end.p0 ( ptr nonnull"))
    {
        let (a_tok, rest) = after.split_first()?;
        if !whole(lit(rest, ")")) {
            return None;
        }
        let &idx = slot_map.get(&crate::llvm_panic_alloca::strip_local(a_tok)?)?;
        touched.insert(idx);
        return Some(());
    }

    // 2. `%p = getelementptr inbounds nuw i8, ptr %base, <ix_ty> <nat>`
    if let Some(after_def) = def(&w)
        && let Some(after) = lit(after_def, "getelementptr inbounds nuw i8 , ptr")
    {
        let (base_tok, rest) = after.split_first()?;
        let rest = lit(rest, &format!(", {ix_ty}"))?;
        let (off_tok, rest) = rest.split_first()?;
        if !rest.is_empty() || !nat(off_tok) {
            return None;
        }
        let d = crate::llvm_panic_alloca::strip_local(w[0])?;
        if outside_defs.contains(&d) || ptrs.contains_key(&d) || ints.contains_key(&d) {
            return None;
        }
        let &(idx, off) = ptrs.get(&crate::llvm_panic_alloca::strip_local(base_tok)?)?;
        let next = off.checked_add(off_tok.parse::<u64>().ok()?)?;
        if next > slots[idx].bytes {
            return None;
        }
        ptrs.insert(d, (idx, next));
        touched.insert(idx);
        return Some(());
    }

    // 3. `%v = ptrtoint ptr %base to <ix_ty>`
    if let Some(after_def) = def(&w)
        && let Some(after) = lit(after_def, "ptrtoint ptr")
    {
        let (base_tok, rest) = after.split_first()?;
        if !whole(lit(rest, &format!("to {ix_ty}"))) {
            return None;
        }
        let d = crate::llvm_panic_alloca::strip_local(w[0])?;
        if outside_defs.contains(&d) || ptrs.contains_key(&d) || ints.contains_key(&d) {
            return None;
        }
        let &(idx, _) = ptrs.get(&crate::llvm_panic_alloca::strip_local(base_tok)?)?;
        ints.insert(d, ix_bits);
        touched.insert(idx);
        return Some(());
    }

    // 4. `store <ty> <val>, ptr %dst, align <pow2>`
    let after = lit(&w, "store")?;
    let (store_bytes, rest) = if let Some(after) = lit(after, "ptr") {
        let (val_tok, rest) = after.split_first()?;
        if local(val_tok) {
            let &(src_idx, _) = ptrs.get(&crate::llvm_panic_alloca::strip_local(val_tok)?)?;
            touched.insert(src_idx);
        } else if !global(val_tok)
            || !val_tok.starts_with("@_RNvX")
            || !val_tok.ends_with("5Debug3fmt")
        {
            return None;
        }
        (u64::from(ix_bits / 8), rest)
    } else {
        let (bw, after) = width(after)?;
        if !matches!(bw, 8 | 16 | 32 | 64) {
            return None;
        }
        let rest = if bw == ix_bits
            && let Some(after_expr) = lit(after, "ptrtoint ( ptr")
        {
            let (g_tok, rest) = after_expr.split_first()?;
            if !global(g_tok) {
                return None;
            }
            lit(rest, &format!("to {ix_ty} )"))?
        } else {
            let (val_tok, rest) = after.split_first()?;
            if local(val_tok) {
                let v = crate::llvm_panic_alloca::strip_local(val_tok)?;
                let outside = if bw == 64 { entry_sexts } else { outside_defs };
                if ints.get(&v) != Some(&bw) && !outside.contains(&v) {
                    return None;
                }
            } else if !int_of(val_tok, bw) {
                return None;
            }
            rest
        };
        (u64::from(bw / 8), rest)
    };
    let rest = lit(rest, ", ptr")?;
    let (dst_tok, rest) = rest.split_first()?;
    if !whole(one(lit(rest, ", align")?, pow2)) {
        return None;
    }
    let &(idx, off) = ptrs.get(&crate::llvm_panic_alloca::strip_local(dst_tok)?)?;
    if off.checked_add(store_bytes)? > slots[idx].bytes {
        return None;
    }
    touched.insert(idx);
    Some(())
}

#[allow(clippy::too_many_arguments)]
fn check_and_rewrite_call(
    raw: &str,
    clean: &str,
    slots: &[Slot],
    ptrs: &BTreeMap<String, (usize, u64)>,
    ints: &BTreeMap<String, u32>,
    outside_defs: &BTreeSet<String>,
    noreturn: &[String],
    touched: &mut BTreeSet<usize>,
    target: Target,
) -> Option<String> {
    let toks = crate::llvm_panic_alloca::lex_indented(clean, false)?;
    let w: Vec<&str> = toks.iter().map(String::as_str).collect();
    let ix_ty = target.usize_type();
    let ix_bits = target.bits();

    let (has_tail, after) = match lit(&w, "tail") {
        Some(r) => (true, r),
        None => (false, w.as_slice()),
    };
    let after = lit(after, "call void")?;
    let (callee_tok, after) = after.split_first()?;
    let callee = callee_tok.strip_prefix('@')?;
    if callee.starts_with("llvm.")
        || callee == "rust_eh_personality"
        || !noreturn.iter().any(|n| n == callee)
    {
        return None;
    }
    let mut cur = lit(after, "(")?;
    let mut rebuilt: Vec<&str> = Vec::with_capacity(w.len() + 6);
    if has_tail {
        rebuilt.push("tail");
    }
    rebuilt.extend(["call", "void", callee_tok, "("]);

    if let Some(rest) = lit(cur, ")") {
        rebuilt.push(")");
        cur = rest;
    } else {
        loop {
            let next = if let Some(r) = lit(cur, &format!("{ix_ty} noundef")) {
                let (v_tok, r) = r.split_first()?;
                if local(v_tok) {
                    let v = crate::llvm_panic_alloca::strip_local(v_tok)?;
                    if ints.get(&v) != Some(&ix_bits) && !outside_defs.contains(&v) {
                        return None;
                    }
                } else if !int_of(v_tok, ix_bits) {
                    return None;
                }
                rebuilt.extend([ix_ty, "noundef", v_tok]);
                r
            } else if let Some(r) = lit(cur, "i8 noundef") {
                let (has_zext, r) = match lit(r, "zeroext") {
                    Some(r2) => (true, r2),
                    None => (false, r),
                };
                let (v_tok, r) = r.split_first()?;
                if !int_of(v_tok, 8) {
                    return None;
                }
                rebuilt.extend(["i8", "noundef"]);
                if has_zext {
                    rebuilt.push("zeroext");
                }
                rebuilt.push(v_tok);
                r
            } else if let Some(r) = lit(cur, "ptr noundef nonnull") {
                if let Some((p_tok, r2)) = r.split_first().filter(|(s, _)| local(s)) {
                    let &(idx, _) = ptrs.get(&crate::llvm_panic_alloca::strip_local(p_tok)?)?;
                    touched.insert(idx);
                    rebuilt.extend([
                        "ptr", "noundef", "nonnull", "inttoptr", "(", ix_ty, "1", "to", "ptr", ")",
                    ]);
                    r2
                } else if let Some((g_tok, r2)) = r.split_first().filter(|(s, _)| global(s)) {
                    rebuilt.extend(["ptr", "noundef", "nonnull", g_tok]);
                    r2
                } else {
                    let cast = format!("inttoptr ( {ix_ty}");
                    let r2 = lit(r, &cast)?;
                    let (n_tok, r2) = r2.split_first().filter(|(s, _)| nat(s))?;
                    let r2 = lit(r2, "to ptr )")?;
                    rebuilt.extend([
                        "ptr", "noundef", "nonnull", "inttoptr", "(", ix_ty, n_tok, "to", "ptr",
                        ")",
                    ]);
                    r2
                }
            } else if let Some(r) = lit(cur, &format!("ptr nonnull inttoptr ( {ix_ty}")) {
                let (n_tok, r2) = r.split_first().filter(|(s, _)| nat(s))?;
                let r2 = lit(r2, "to ptr )")?;
                rebuilt.extend([
                    "ptr", "nonnull", "inttoptr", "(", ix_ty, n_tok, "to", "ptr", ")",
                ]);
                r2
            } else {
                let start = cur;
                let r = lit(
                    opt(lit(cur, "ptr noalias nofree noundef")?, "nonnull"),
                    "readonly",
                )?;
                let r = lit(r, "align").and_then(|x| one(x, pow2)).unwrap_or(r);
                let r = lit(r, "captures ( address , read_provenance )")?;
                let (deref, r) = if let Some(after_d) = lit(r, "dereferenceable (") {
                    let (n_tok, r2) = after_d.split_first().filter(|(s, _)| nat(s))?;
                    (Some(n_tok.parse::<u64>().ok()?), lit(r2, ")")?)
                } else {
                    (None, r)
                };
                if let Some(r) = one(r, global) {
                    let consumed = start.len() - r.len();
                    rebuilt.extend_from_slice(&start[..consumed]);
                    r
                } else {
                    let (p_tok, r) = r.split_first().filter(|(s, _)| local(s))?;
                    let &(idx, off) = ptrs.get(&crate::llvm_panic_alloca::strip_local(p_tok)?)?;
                    if let Some(n) = deref
                        && off.checked_add(n).is_none_or(|end| end > slots[idx].bytes)
                    {
                        return None;
                    }
                    touched.insert(idx);
                    rebuilt.extend([
                        "ptr", "noundef", "nonnull", "inttoptr", "(", ix_ty, "1", "to", "ptr", ")",
                    ]);
                    r
                }
            };
            if let Some(r) = lit(next, ",") {
                rebuilt.push(",");
                cur = r;
            } else {
                cur = lit(next, ")")?;
                rebuilt.push(")");
                break;
            }
        }
    }
    let (grp_tok, rest) = cur.split_first()?;
    if !group(grp_tok) || !rest.is_empty() {
        return None;
    }
    rebuilt.push(grp_tok);
    let suffix = &raw[clean.len()..];
    Some(format!(
        "{}{suffix}",
        llvm_printed(true, false, &rebuilt, false)
    ))
}

/// Collect exact `[tail] call void @llvm.lifetime.start.p0|end.p0(ptr nonnull %a)`
/// lines targeting an entry stack slot across all blocks.
pub(crate) fn slot_lifetimes(
    clean: &[&str],
    blocks: &[Blk],
    slots: &[Slot],
) -> BTreeMap<usize, String> {
    blocks
        .iter()
        .flat_map(|b| &b.lines)
        .filter_map(|&line| {
            let toks = crate::llvm_panic_alloca::lex_indented(clean[line], false)?;
            let w: Vec<&str> = toks.iter().map(String::as_str).collect();
            let after = lit(opt(&w, "tail"), "call void")?;
            let after = lit(after, "@llvm.lifetime.start.p0 ( ptr nonnull")
                .or_else(|| lit(after, "@llvm.lifetime.end.p0 ( ptr nonnull"))?;
            let (a_tok, rest) = after.split_first()?;
            if !whole(lit(rest, ")")) {
                return None;
            }
            let name = crate::llvm_panic_alloca::strip_local(a_tok)?;
            slots.iter().any(|s| s.name == name).then_some((line, name))
        })
        .collect()
}
