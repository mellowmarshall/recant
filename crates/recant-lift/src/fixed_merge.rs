//! Branch-join merging of array bytes for `crate::fixed` (#1031, #1193).

use crate::fixed_mem::{Array, Byte, Cells, Out};
use crate::fixed_val::literal;

/// Extract a whole `sw`-bit operand from `slice` on a tagged `writeonly`
/// `sret` slot (`None` bytes refine to canonical `0`).
fn tagged_word(slice: &[Option<Byte>], sw: u32) -> Option<String> {
    if slice.iter().all(Option::is_none) {
        return Some("0".to_string());
    }
    if slice.iter().all(|c| matches!(c, Some(Byte::Const(_)))) {
        let v = slice.iter().enumerate().fold(0u64, |acc, (i, c)| match c {
            Some(Byte::Const(b)) => acc | (u64::from(*b) << (8 * i)),
            _ => acc,
        });
        return Some(literal(v, sw));
    }
    if let Some(Byte::Part(v, w, 0)) = &slice[0]
        && *w == sw
        && slice.iter().enumerate().all(|(i, c)| {
            matches!(c, Some(Byte::Part(u, uw, j)) if u == v && *uw == sw && *j as usize == i)
        })
    {
        return Some(v.clone());
    }
    None
}

/// Merge two branch arms on a tagged `writeonly` `sret` slot (`arrays[k]`),
/// refining unwritten variant bytes to canonical `0` and emitting word-width
/// `phi`s for aligned `i16`/`i32` variant payloads.
fn merge_tagged(
    (out, n): (&mut Out, usize),
    dst: &mut [Option<Byte>],
    (k, name): (usize, &str),
    (xs, ys): (&[Option<Byte>], &[Option<Byte>]),
    (la, lb): (&str, &str),
) -> Result<(), String> {
    if xs[0] != ys[0] {
        if xs[0].is_none() || ys[0].is_none() {
            return Err(format!(
                "a byte of `%{name}` stored on one arm of a branch only"
            ));
        }
        let byte0 = |c: &Option<Byte>| match c {
            Some(Byte::Const(v)) => Ok(literal(u64::from(*v), 8)),
            Some(Byte::Part(v, 8, _)) => Ok(v.clone()),
            _ => Err(format!(
                "a byte of `%{name}` at a join that is no `i8` on both arms"
            )),
        };
        let (vx, vy) = (byte0(&xs[0])?, byte0(&ys[0])?);
        let p = out.name();
        out.emit(n, format!("%{p} = phi i8 [ {vx}, %{la} ], [ {vy}, %{lb} ]"))?;
        if let (Some(Byte::Const(ca)), Some(Byte::Const(cb))) = (&xs[0], &ys[0])
            && ca != cb
        {
            out.tag_phis
                .insert(format!("%{p}"), (la.to_string(), lb.to_string()));
        }
        dst[0] = Some(Byte::Part(format!("%{p}"), 8, 0));
    }
    let a_only = (1..xs.len()).any(|j| xs[j].is_some() && ys[j].is_none());
    let b_only = (1..xs.len()).any(|j| ys[j].is_some() && xs[j].is_none());
    if a_only || b_only {
        if !(a_only && b_only) {
            return Err(format!(
                "a tagged return slot `%{name}` arm with no exclusive payload"
            ));
        }
        if out
            .tagged_joins
            .insert(k, (la.to_string(), lb.to_string()))
            .is_some()
        {
            return Err(format!("multiple tagged joins on `%{name}`"));
        }
    }
    let mut i = 1usize;
    while i < xs.len() {
        if xs[i] == ys[i] {
            i += 1;
            continue;
        }
        if let Some(&sw) = out.store_widths.get(&(k, i as u32))
            && matches!(sw, 16 | 32)
        {
            let sn = (sw / 8) as usize;
            if i.is_multiple_of(sn)
                && i + sn <= xs.len()
                && let (Some(vx), Some(vy)) = (
                    tagged_word(&xs[i..i + sn], sw),
                    tagged_word(&ys[i..i + sn], sw),
                )
            {
                if vx == vy {
                    if xs[i].is_none() {
                        dst[i..i + sn].clone_from_slice(&ys[i..i + sn]);
                    }
                } else {
                    let p = out.name();
                    out.emit(
                        n,
                        format!("%{p} = phi i{sw} [ {vx}, %{la} ], [ {vy}, %{lb} ]"),
                    )?;
                    for (j, cell) in dst[i..i + sn].iter_mut().enumerate() {
                        *cell = Some(Byte::Part(format!("%{p}"), sw, j as u32));
                    }
                }
                i += sn;
                continue;
            }
            return Err(format!(
                "a byte of `%{name}` at a join that is no `i8` on both arms"
            ));
        }
        let byte_op = |c: &Option<Byte>| match c {
            None => Ok("0".to_string()),
            Some(Byte::Const(v)) => Ok(literal(u64::from(*v), 8)),
            Some(Byte::Part(v, 8, _)) => Ok(v.clone()),
            _ => Err(format!(
                "a byte of `%{name}` at a join that is no `i8` on both arms"
            )),
        };
        let (vx, vy) = (byte_op(&xs[i])?, byte_op(&ys[i])?);
        if vx == vy {
            if xs[i].is_none() {
                dst[i] = ys[i].clone();
            }
        } else {
            let p = out.name();
            out.emit(n, format!("%{p} = phi i8 [ {vx}, %{la} ], [ {vy}, %{lb} ]"))?;
            dst[i] = Some(Byte::Part(format!("%{p}"), 8, 0));
        }
        i += 1;
    }
    Ok(())
}

/// The bytes after a join of two arms (`a` from block `la`, `b` from `lb`).
pub(crate) fn merge(
    (out, n): (&mut Out, usize),
    (a, b, arrays): (&Cells, &Cells, &[Array]),
    (la, lb): (&str, &str),
) -> Result<Cells, String> {
    let mut cells = a.clone();
    for (k, (xs, ys)) in a.iter().zip(b).enumerate() {
        if arrays[k].tagged {
            merge_tagged(
                (out, n),
                &mut cells[k],
                (k, &arrays[k].name),
                (xs, ys),
                (la, lb),
            )?;
            continue;
        }
        for (i, (x, y)) in xs.iter().zip(ys).enumerate() {
            if x == y {
                continue;
            }
            let caller = |c: &Option<Byte>| matches!(c, None | Some(Byte::In(..)));
            if caller(x) && caller(y) {
                cells[k][i] = None;
                continue;
            }
            let name = &arrays[k].name;
            if caller(x) || caller(y) {
                return Err(format!(
                    "a byte of `%{name}` stored on one arm of a branch only"
                ));
            }
            let eight = |c: &Option<Byte>| match c {
                Some(Byte::Const(v)) => Ok(literal(u64::from(*v), 8)),
                Some(Byte::In(v, 8, _) | Byte::Part(v, 8, _)) => Ok(v.clone()),
                _ => Err(format!(
                    "a byte of `%{name}` at a join that is no `i8` on both arms"
                )),
            };
            let (vx, vy) = (eight(x)?, eight(y)?);
            let p = out.name();
            out.emit(n, format!("%{p} = phi i8 [ {vx}, %{la} ], [ {vy}, %{lb} ]"))?;
            cells[k][i] = Some(Byte::Part(format!("%{p}"), 8, 0));
        }
    }
    Ok(cells)
}
