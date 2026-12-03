//! Branch-join merging of array bytes for [`crate::llvm_fixed`] (#1031, #1193):
//! trusted code, written apart from the lifter's (`recant_lift::fixed_merge`).

use crate::llvm_fixed_mem::{Arr, B, Mem, Text, lit};
use std::collections::BTreeSet;

fn tagged_word(mem: &Mem, k: usize, i: u32, sw: u32) -> Option<String> {
    let sn = sw / 8;
    let slice: Vec<Option<&B>> = (i..i + sn).map(|o| mem.get(&(k, o))).collect();
    if slice.iter().all(Option::is_none) {
        return Some("0".to_string());
    }
    if slice.iter().all(|c| matches!(c, Some(B::K(_)))) {
        let v = slice.iter().enumerate().fold(0u64, |acc, (j, c)| match c {
            Some(B::K(b)) => acc | (u64::from(*b) << (8 * j)),
            _ => acc,
        });
        return Some(lit(v, sw));
    }
    if let Some(B::Put(v, w, 0)) = slice[0]
        && *w == sw
        && slice.iter().enumerate().all(
            |(j, c)| matches!(c, Some(B::Put(u, uw, pos)) if u == v && *uw == sw && *pos as usize == j),
        )
    {
        return Some(v.clone());
    }
    None
}

fn join_tagged(
    t: &mut Text,
    m: &mut Mem,
    (k, arr): (usize, &Arr),
    (a, b): (&Mem, &Mem),
    (la, lb): (&str, &str),
) -> Result<(), String> {
    let (x0, y0) = (a.get(&(k, 0)), b.get(&(k, 0)));
    if x0 != y0 {
        if x0.is_none() || y0.is_none() {
            return Err(format!(
                "a byte of `%{}` stored on one arm of a branch only",
                arr.name
            ));
        }
        let op0 = |c: Option<&B>| match c {
            Some(B::K(v)) => Ok(lit(u64::from(*v), 8)),
            Some(B::Put(v, 8, _)) => Ok(v.clone()),
            _ => Err(format!(
                "a byte of `%{}` at a join that is no `i8` on both arms",
                arr.name
            )),
        };
        let (ox, oy) = (op0(x0)?, op0(y0)?);
        let p = t.fresh();
        t.put(format!("%{p} = phi i8 [ {ox}, %{la} ], [ {oy}, %{lb} ]"))?;
        if let (Some(B::K(ca)), Some(B::K(cb))) = (x0, y0)
            && ca != cb
        {
            t.tag_phis
                .insert(format!("%{p}"), (la.to_string(), lb.to_string()));
        }
        m.insert((k, 0), B::Put(format!("%{p}"), 8, 0));
    }
    let a_only = (1..arr.size).any(|j| a.contains_key(&(k, j)) && !b.contains_key(&(k, j)));
    let b_only = (1..arr.size).any(|j| b.contains_key(&(k, j)) && !a.contains_key(&(k, j)));
    if a_only || b_only {
        if !(a_only && b_only) {
            return Err(format!(
                "a tagged return slot `%{}` arm with no exclusive payload",
                arr.name
            ));
        }
        if t.tagged_joins
            .insert(k, (la.to_string(), lb.to_string()))
            .is_some()
        {
            return Err(format!("multiple tagged joins on `%{}`", arr.name));
        }
    }
    let mut i = 1u32;
    while i < arr.size {
        let (x, y) = (a.get(&(k, i)), b.get(&(k, i)));
        if x == y {
            i += 1;
            continue;
        }
        if let Some(&sw) = t.store_widths.get(&(k, i))
            && matches!(sw, 16 | 32)
        {
            let sn = sw / 8;
            if i.is_multiple_of(sn)
                && i + sn <= arr.size
                && let (Some(ox), Some(oy)) = (tagged_word(a, k, i, sw), tagged_word(b, k, i, sw))
            {
                if ox == oy {
                    if x.is_none() {
                        for o in i..i + sn {
                            if let Some(v) = b.get(&(k, o)) {
                                m.insert((k, o), v.clone());
                            }
                        }
                    }
                } else {
                    let p = t.fresh();
                    t.put(format!("%{p} = phi i{sw} [ {ox}, %{la} ], [ {oy}, %{lb} ]"))?;
                    for j in 0..sn {
                        m.insert((k, i + j), B::Put(format!("%{p}"), sw, j));
                    }
                }
                i += sn;
                continue;
            }
            return Err(format!(
                "a byte of `%{}` at a join that is no `i8` on both arms",
                arr.name
            ));
        }
        let op = |c: Option<&B>| match c {
            None => Ok("0".to_string()),
            Some(B::K(v)) => Ok(lit(u64::from(*v), 8)),
            Some(B::Put(v, 8, _)) => Ok(v.clone()),
            _ => Err(format!(
                "a byte of `%{}` at a join that is no `i8` on both arms",
                arr.name
            )),
        };
        let (ox, oy) = (op(x)?, op(y)?);
        if ox == oy {
            if x.is_none()
                && let Some(v) = y
            {
                m.insert((k, i), v.clone());
            }
        } else {
            let p = t.fresh();
            t.put(format!("%{p} = phi i8 [ {ox}, %{la} ], [ {oy}, %{lb} ]"))?;
            m.insert((k, i), B::Put(format!("%{p}"), 8, 0));
        }
        i += 1;
    }
    Ok(())
}

/// The bytes after a join (the lifter's `fixed_merge::merge`).
pub(crate) fn join(
    t: &mut Text,
    (a, b, arrs): (&Mem, &Mem, &[Arr]),
    (la, lb): (&str, &str),
) -> Result<Mem, String> {
    let mut m = a.clone();
    let tagged_arrays: BTreeSet<usize> = arrs
        .iter()
        .enumerate()
        .filter_map(|(k, arr)| arr.tagged.then_some(k))
        .collect();
    for &k in &tagged_arrays {
        join_tagged(t, &mut m, (k, &arrs[k]), (a, b), (la, lb))?;
    }
    let keys: BTreeSet<(usize, u32)> = a
        .keys()
        .chain(b.keys())
        .copied()
        .filter(|(k, _)| !tagged_arrays.contains(k))
        .collect();
    for key in keys {
        let (x, y) = (a.get(&key), b.get(&key));
        if x == y {
            continue;
        }
        let caller = |c: Option<&B>| matches!(c, None | Some(B::Read(..)));
        if caller(x) && caller(y) {
            m.remove(&key);
            continue;
        }
        let name = &arrs[key.0].name;
        if caller(x) != caller(y) {
            return Err(format!(
                "a byte of `%{name}` stored on one arm of a branch only"
            ));
        }
        let op = |c: Option<&B>| match c {
            Some(B::K(v)) => Ok(lit(u64::from(*v), 8)),
            Some(B::Read(v, 8, _) | B::Put(v, 8, _)) => Ok(v.clone()),
            _ => Err(format!(
                "a byte of `%{name}` at a join that is no `i8` on both arms"
            )),
        };
        let (ox, oy) = (op(x)?, op(y)?);
        let p = t.fresh();
        t.put(format!("%{p} = phi i8 [ {ox}, %{la} ], [ {oy}, %{lb} ]"))?;
        m.insert(key, B::Put(format!("%{p}"), 8, 0));
    }
    Ok(m)
}
