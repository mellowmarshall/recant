//! Static bounds, mutability, and aliasing verification for call-with-array
//! sites (#507, #462).

use crate::local_array_scan::{const_gep_offset, parse_alloca};
use crate::parse::{group, parts};
use crate::target::Target;
use std::collections::HashMap;

type Line = (usize, String);
type Fail = (usize, String);

#[derive(Clone, Debug)]
struct Root {
    id: String,
    bytes: Option<u32>,
    readonly: bool,
    noalias: bool,
    is_local: bool,
}

#[derive(Clone, Debug)]
struct Prov {
    root: Root,
    offset: u32,
}

#[derive(Clone, Debug)]
struct PtrArg {
    name: String,
    deref: Option<u32>,
}

#[derive(Clone, Debug)]
struct PtrParam {
    noalias: bool,
    readonly: bool,
    deref: Option<u32>,
}

#[derive(Clone, Debug)]
struct SliceUse {
    arg_name: String,
    root_id: String,
    is_local: bool,
    root_noalias: bool,
    range: (u32, u32),
    readonly: bool,
}

fn deref_of(s: &str) -> Option<u32> {
    let (_, rest) = s.split_once("dereferenceable(")?;
    rest.split_once(')')?.0.trim().parse::<u32>().ok()
}

fn param_slice(def: &str) -> Option<&str> {
    let at = def.find('@')?;
    group(def, at + def[at..].find('(')?).map(|(ps, _)| ps)
}

fn parse_caller_roots(def: &str) -> HashMap<String, Prov> {
    let mut map = HashMap::new();
    let Some(ps) = param_slice(def) else {
        return map;
    };
    for p in parts(ps) {
        let ws: Vec<&str> = p.split_whitespace().collect();
        if ws.first() != Some(&"ptr") {
            continue;
        }
        let Some(name) = ws.last().and_then(|t| t.strip_prefix('%')) else {
            continue;
        };
        let id = name.trim_matches('"').to_string();
        let root = Root {
            id: id.clone(),
            bytes: deref_of(p),
            readonly: ws.contains(&"readonly"),
            noalias: ws.contains(&"noalias"),
            is_local: false,
        };
        map.insert(id, Prov { root, offset: 0 });
    }
    map
}

fn ptr_arms<'a>(op: &str, rest: &'a str) -> Option<Vec<&'a str>> {
    if op == "phi" {
        let edges = rest.strip_prefix("ptr ")?;
        return Some(
            edges
                .split("],")
                .map(|e| {
                    e.trim()
                        .trim_start_matches('[')
                        .split(',')
                        .next()
                        .unwrap_or_default()
                        .trim()
                })
                .collect(),
        );
    }
    if op == "select" {
        let ps = parts(rest);
        if ps.len() == 3 {
            return Some(vec![
                ps[1].strip_prefix("ptr ")?.trim(),
                ps[2].strip_prefix("ptr ")?.trim(),
            ]);
        }
    }
    None
}

fn arms_prov(arms: &[&str], map: &HashMap<String, Prov>) -> Option<Prov> {
    let mut found: Option<Prov> = None;
    for &tok in arms {
        if tok == "null" || tok == "undef" || tok == "poison" {
            return None;
        }
        let n = tok.strip_prefix('%')?.trim_matches('"');
        let p = map.get(n)?;
        match &found {
            Some(prev) if prev.root.id != p.root.id || prev.offset != p.offset => return None,
            Some(_) => {}
            None => found = Some(p.clone()),
        }
    }
    found
}

fn build_provenance(body: &[Line], target: Target) -> HashMap<String, Prov> {
    let mut map = parse_caller_roots(&body[0].1);
    for _ in 0..16 {
        let mut changed = false;
        for (_, raw) in body.iter().skip(1) {
            let text = crate::line::text(raw).unwrap_or_default().trim();
            let Some((v, rhs)) = crate::line::assignment(text) else {
                continue;
            };
            if map.contains_key(&v) {
                continue;
            }
            let (op, rest) = rhs.split_once(' ').unwrap_or((rhs, ""));
            let ps = parts(rest);
            if op == "alloca"
                && let Some(layout) = parse_alloca(&ps)
            {
                let root = Root {
                    id: v.clone(),
                    bytes: Some(layout.total_bytes),
                    readonly: false,
                    noalias: true,
                    is_local: true,
                };
                map.insert(v, Prov { root, offset: 0 });
                changed = true;
            } else if op == "getelementptr"
                && let Some(('%', base_name)) = ps.get(1).and_then(|b| crate::line::operand(b))
                && let Some(base) = map.get(&base_name).cloned()
                && let Some(bound) = base.root.bytes
                && let Some(offset) = const_gep_offset(&ps, target, base.offset, bound)
            {
                map.insert(
                    v,
                    Prov {
                        root: base.root,
                        offset,
                    },
                );
                changed = true;
            } else if let Some(arms) = ptr_arms(op, rest)
                && let Some(prov) = arms_prov(&arms, &map)
            {
                map.insert(v, prov);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    map
}

fn block_label(raw: &str) -> Option<&str> {
    let text = crate::line::text(raw).ok()?;
    (!raw.starts_with(char::is_whitespace))
        .then(|| text.trim().strip_suffix(':'))
        .flatten()
        .map(|s| s.trim_matches('"'))
}

fn is_nonnull_guarded(body: &[Line], call_idx: usize, arg_name: &str) -> bool {
    let first_blk = body.iter().skip(1).find_map(|(_, l)| block_label(l));
    let Some(call_blk) = body[..call_idx]
        .iter()
        .rev()
        .find_map(|(_, l)| block_label(l))
    else {
        return false;
    };
    if first_blk == Some(call_blk) {
        return false;
    }
    let mut icmps: HashMap<String, (bool, String)> = HashMap::new();
    let mut preds: Vec<Option<(String, String, String)>> = Vec::new();
    for (_, raw) in body.iter().skip(1) {
        let text = crate::line::text(raw).unwrap_or_default().trim();
        if let Some((v, rhs)) = crate::line::assignment(text) {
            if let Some(rest) = rhs.strip_prefix("icmp ") {
                let ps = parts(rest);
                if ps.len() == 2
                    && let Some((pred, lhs)) = ps[0].split_once(" ptr ")
                    && matches!(pred, "eq" | "ne")
                {
                    let (a, b) = (lhs.trim(), ps[1].trim());
                    let other = (b == "null").then_some(a).or((a == "null").then_some(b));
                    if let Some(n) = other.and_then(|s| s.strip_prefix('%')) {
                        icmps.insert(v, (pred == "eq", n.trim_matches('"').to_string()));
                    }
                }
            }
        } else if let Some(rest) = text.strip_prefix("br ") {
            let ps = parts(rest);
            fn strip_lbl(s: &str) -> Option<&str> {
                s.strip_prefix("label %").map(|x| x.trim_matches('"'))
            }
            if ps.len() == 1 && strip_lbl(ps[0]) == Some(call_blk) {
                preds.push(None);
            } else if ps.len() == 3
                && let (Some(c), Some(t), Some(f)) = (
                    ps[0].strip_prefix("i1 %").map(|s| s.trim_matches('"')),
                    strip_lbl(ps[1]),
                    strip_lbl(ps[2]),
                )
                && (t == call_blk || f == call_blk)
            {
                preds.push(Some((c.into(), t.into(), f.into())));
            }
        }
    }
    let [Some((cond, t, f))] = preds.as_slice() else {
        return false;
    };
    t != f
        && icmps.get(cond).is_some_and(|(is_eq, var)| {
            var == arg_name && ((*is_eq && f == call_blk) || (!*is_eq && t == call_blk))
        })
}

fn guarded_ptr_iter(
    body: &[Line],
    call_idx: usize,
    arg_name: &str,
    prov: &HashMap<String, Prov>,
) -> Option<Root> {
    if !is_nonnull_guarded(body, call_idx, arg_name) {
        return None;
    }
    let texts: Vec<&str> = body
        .iter()
        .skip(1)
        .map(|(_, raw)| crate::line::text(raw).unwrap_or_default().trim())
        .collect();
    let mut defs: HashMap<String, (&str, &str)> = HashMap::new();
    for &text in &texts {
        if let Some((v, rhs)) = crate::line::assignment(text) {
            defs.insert(v, rhs.split_once(' ').unwrap_or((rhs, "")));
        }
    }
    let mut cur = arg_name.to_string();
    for _ in 0..8 {
        let &(op, rest) = defs.get(&cur)?;
        let arms = ptr_arms(op, rest)?;
        let [a, b] = arms.as_slice() else {
            return None;
        };
        if op == "select" {
            let next = (*a == "null")
                .then_some(*b)
                .or((*b == "null").then_some(*a))?;
            cur = next.strip_prefix('%')?.trim_matches('"').to_string();
        } else if op == "phi" {
            let (na, nb) = (
                a.strip_prefix('%')?.trim_matches('"'),
                b.strip_prefix('%')?.trim_matches('"'),
            );
            let (init_n, step_n) = if prov.contains_key(na) {
                (na, nb)
            } else if prov.contains_key(nb) {
                (nb, na)
            } else {
                return None;
            };
            let init_p = prov.get(init_n)?;
            init_p.root.bytes?;
            let &(sop, srest) = defs.get(step_n)?;
            let sps = parts(srest);
            let stepped = sop == "getelementptr"
                && sps.first().copied() == Some("inbounds nuw i8")
                && sps
                    .get(1)
                    .and_then(|x| crate::line::operand(x))
                    .is_some_and(|(s, base)| s == '%' && base == cur);
            return stepped.then(|| init_p.root.clone());
        } else {
            return None;
        }
    }
    None
}

fn parse_call_ptr_args(raw: &str) -> Vec<(usize, PtrArg)> {
    let text = crate::line::text(raw).unwrap_or_default();
    let Some(at) = text.find('@') else {
        return Vec::new();
    };
    let Some(rel) = text[at..].find('(') else {
        return Vec::new();
    };
    let Some((args_s, _)) = group(text, at + rel) else {
        return Vec::new();
    };
    parts(args_s)
        .into_iter()
        .enumerate()
        .filter_map(|(idx, a)| {
            let ws: Vec<&str> = a.split_whitespace().collect();
            (ws.first() == Some(&"ptr")).then_some(())?;
            let name = ws.last()?.strip_prefix('%')?.trim_matches('"').to_string();
            Some((
                idx,
                PtrArg {
                    name,
                    deref: deref_of(a),
                },
            ))
        })
        .collect()
}

fn parse_callee_ptr_params(def: &str) -> HashMap<usize, PtrParam> {
    let Some(ps) = param_slice(def) else {
        return HashMap::new();
    };
    parts(ps)
        .into_iter()
        .enumerate()
        .filter_map(|(idx, p)| {
            let ws: Vec<&str> = p.split_whitespace().collect();
            (ws.first() == Some(&"ptr")).then_some((
                idx,
                PtrParam {
                    noalias: ws.contains(&"noalias"),
                    readonly: ws.contains(&"readonly"),
                    deref: deref_of(p),
                },
            ))
        })
        .collect()
}

/// Verify static bounds, mutability, and non-aliasing on every pointer
/// argument of the call at `body[call_idx]` against `callee_def`.
pub(crate) fn verify_call(
    body: &[Line],
    call_idx: usize,
    callee_def: &str,
    target: Target,
) -> Result<(), Fail> {
    let ptr_args = parse_call_ptr_args(&body[call_idx].1);
    if ptr_args.is_empty() {
        return Ok(());
    }
    let line = body[call_idx].0;
    let err = |msg: String| Err((line, msg));
    let plain_void = body[call_idx].1.trim_start().starts_with("call void ");
    let prov = build_provenance(body, target);
    let callee_params = parse_callee_ptr_params(callee_def);
    let mut uses = Vec::with_capacity(ptr_args.len());
    for (idx, arg) in ptr_args {
        let Some(cp) = callee_params.get(&idx) else {
            return err(format!(
                "pointer argument `%{}` does not match a pointer parameter",
                arg.name
            ));
        };
        let (root, exact_off) = if let Some(p) = prov.get(&arg.name) {
            (p.root.clone(), Some(p.offset))
        } else if plain_void && let Some(r) = guarded_ptr_iter(body, call_idx, &arg.name, &prov) {
            (r, None)
        } else {
            return err(format!(
                "pointer argument `%{}` has no statically bounded array base or constant offset",
                arg.name
            ));
        };
        if !cp.noalias {
            return err(format!("callee pointer parameter {idx} lacks `noalias`"));
        }
        let Some(req) = cp.deref.or(arg.deref) else {
            return err(format!(
                "pointer argument `%{}` lacks `dereferenceable` bound",
                arg.name
            ));
        };
        if let (Some(ad), Some(pd)) = (arg.deref, cp.deref)
            && ad < pd
        {
            return err(format!(
                "pointer argument `%{}` `dereferenceable({ad})` is smaller than callee `dereferenceable({pd})`",
                arg.name
            ));
        }
        let Some(root_bytes) = root.bytes else {
            return err(format!(
                "pointer argument `%{}` has no known array byte size",
                arg.name
            ));
        };
        let span = req.max(arg.deref.unwrap_or(0));
        let range = match exact_off {
            Some(off) => {
                if off.checked_add(span).is_none_or(|end| end > root_bytes) {
                    return err(format!(
                        "pointer argument `%{}` range [{off}, {}) out of bounds for {root_bytes} bytes of `%{}`",
                        arg.name,
                        u64::from(off) + u64::from(span),
                        root.id
                    ));
                }
                (off, off + span)
            }
            None => {
                if span > root_bytes {
                    return err(format!(
                        "pointer argument `%{}` size {span} out of bounds for {root_bytes} bytes of `%{}`",
                        arg.name, root.id
                    ));
                }
                (0, root_bytes)
            }
        };
        if root.readonly && !cp.readonly {
            return err(format!(
                "passing `readonly` pointer `%{}` to mutable callee parameter",
                arg.name
            ));
        }
        uses.push(SliceUse {
            arg_name: arg.name,
            root_id: root.id,
            is_local: root.is_local,
            root_noalias: root.noalias,
            range,
            readonly: cp.readonly,
        });
    }
    check_aliasing(line, &uses)
}

fn check_aliasing(line: usize, uses: &[SliceUse]) -> Result<(), Fail> {
    for (u_i, u) in uses.iter().enumerate() {
        for v in &uses[u_i + 1..] {
            if u.readonly && v.readonly {
                continue;
            }
            let (us, ue) = u.range;
            let (vs, ve) = v.range;
            if u.root_id == v.root_id && us < ve && vs < ue {
                return Err((
                    line,
                    format!(
                        "aliasing pointer arguments `%{}` and `%{}` overlap on `%{}`",
                        u.arg_name, v.arg_name, u.root_id
                    ),
                ));
            }
            if !u.is_local && !v.is_local && (!u.root_noalias || !v.root_noalias) {
                return Err((
                    line,
                    format!(
                        "potentially aliasing pointer parameters `%{}` and `%{}` without `noalias`",
                        u.arg_name, v.arg_name
                    ),
                ));
            }
        }
    }
    Ok(())
}
