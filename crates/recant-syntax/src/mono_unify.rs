#![doc = "First-order unification and trait-impl overlap detection for monomorphization."]

use crate::mono_types::{
    ConstArgExpr, GenericArg, GenericParam, GenericParamKind, TypeExpr, TypeKind,
};
use std::collections::{HashMap, HashSet};

pub(crate) fn unify_type(
    pat: &TypeExpr,
    actual: &TypeExpr,
    type_vars: &HashSet<String>,
    const_vars: &HashSet<String>,
    type_out: &mut HashMap<String, TypeExpr>,
    const_out: &mut HashMap<String, u32>,
) -> bool {
    if let TypeKind::Param(name) = &pat.kind
        && type_vars.contains(name)
    {
        if pat.secret && !actual.secret {
            return false;
        }
        let mut bound = actual.clone();
        if pat.secret {
            bound.secret = false;
        }
        return match type_out.get(name) {
            Some(prev) => prev == &bound,
            None => {
                type_out.insert(name.clone(), bound);
                true
            }
        };
    }
    if pat.secret != actual.secret {
        return false;
    }
    match (&pat.kind, &actual.kind) {
        (TypeKind::Scalar(a), TypeKind::Scalar(b)) => a == b,
        (
            TypeKind::Named {
                name: a, args: aa, ..
            },
            TypeKind::Named {
                name: b, args: ba, ..
            },
        ) => {
            a == b
                && aa.len() == ba.len()
                && aa
                    .iter()
                    .zip(ba)
                    .all(|(x, y)| unify_arg(x, y, type_vars, const_vars, type_out, const_out))
        }
        (TypeKind::Array(ae, ad), TypeKind::Array(be, bd))
        | (TypeKind::Simd(ae, ad), TypeKind::Simd(be, bd)) => {
            unify_type(ae, be, type_vars, const_vars, type_out, const_out)
                && unify_dim(ad, bd, const_vars, const_out)
        }
        (TypeKind::Tuple(ae), TypeKind::Tuple(be)) => {
            ae.len() == be.len()
                && ae
                    .iter()
                    .zip(be)
                    .all(|(x, y)| unify_type(x, y, type_vars, const_vars, type_out, const_out))
        }
        (TypeKind::Slice(ae), TypeKind::Slice(be)) => {
            unify_type(ae, be, type_vars, const_vars, type_out, const_out)
        }
        _ => false,
    }
}

pub(crate) fn unify_arg(
    pat: &GenericArg,
    actual: &GenericArg,
    type_vars: &HashSet<String>,
    const_vars: &HashSet<String>,
    type_out: &mut HashMap<String, TypeExpr>,
    const_out: &mut HashMap<String, u32>,
) -> bool {
    match (pat, actual) {
        (GenericArg::Type(a), GenericArg::Type(b)) => {
            unify_type(a, b, type_vars, const_vars, type_out, const_out)
        }
        (GenericArg::Const(a), GenericArg::Const(b)) => unify_dim(a, b, const_vars, const_out),
        _ => false,
    }
}

fn unify_dim(
    pat: &ConstArgExpr,
    actual: &ConstArgExpr,
    const_vars: &HashSet<String>,
    const_out: &mut HashMap<String, u32>,
) -> bool {
    match (pat, actual) {
        (ConstArgExpr::Param(name), ConstArgExpr::Value(v)) if const_vars.contains(name) => {
            match const_out.get(name) {
                Some(prev) => *prev == *v,
                None => {
                    const_out.insert(name.clone(), *v);
                    true
                }
            }
        }
        (ConstArgExpr::Value(a), ConstArgExpr::Value(b)) => a == b,
        (ConstArgExpr::Param(a), ConstArgExpr::Param(b)) => a == b,
        (ConstArgExpr::Raw(a), ConstArgExpr::Raw(b)) => a == b,
        _ => false,
    }
}

#[doc = "First-order unification check for overlapping generic trait impl heads."]
pub(crate) fn impls_overlap(
    left_params: &[GenericParam],
    left_targs: &[GenericArg],
    left_target: &TypeExpr,
    right_params: &[GenericParam],
    right_targs: &[GenericArg],
    right_target: &TypeExpr,
) -> bool {
    if left_targs.len() != right_targs.len() {
        return false;
    }
    let lt = rename_type(left_target, left_params, "$L_");
    let rt = rename_type(right_target, right_params, "$R_");
    let la: Vec<_> = left_targs
        .iter()
        .map(|a| rename_arg(a, left_params, "$L_"))
        .collect();
    let ra: Vec<_> = right_targs
        .iter()
        .map(|a| rename_arg(a, right_params, "$R_"))
        .collect();
    let mut tmap: HashMap<String, TypeExpr> = HashMap::new();
    let mut cmap: HashMap<String, ConstArgExpr> = HashMap::new();
    if !sym_unify_type(&lt, &rt, &mut tmap, &mut cmap) {
        return false;
    }
    la.iter()
        .zip(&ra)
        .all(|(x, y)| sym_unify_arg(x, y, &mut tmap, &mut cmap))
}

fn rename_type(ty: &TypeExpr, params: &[GenericParam], prefix: &str) -> TypeExpr {
    let tnames: HashSet<&str> = params
        .iter()
        .filter(|p| matches!(p.kind, GenericParamKind::Type { .. }))
        .map(|p| p.name.text.as_str())
        .collect();
    let cnames: HashSet<&str> = params
        .iter()
        .filter(|p| matches!(p.kind, GenericParamKind::Const))
        .map(|p| p.name.text.as_str())
        .collect();
    rename_type_inner(ty, &tnames, &cnames, prefix)
}

fn rename_type_inner(
    ty: &TypeExpr,
    tnames: &HashSet<&str>,
    cnames: &HashSet<&str>,
    prefix: &str,
) -> TypeExpr {
    let kind = match &ty.kind {
        TypeKind::Param(n) if tnames.contains(n.as_str()) => {
            TypeKind::Param(format!("{prefix}{n}"))
        }
        TypeKind::Named {
            name,
            args,
            explicit_kind,
        } => TypeKind::Named {
            name: name.clone(),
            args: args
                .iter()
                .map(|a| rename_arg_inner(a, tnames, cnames, prefix))
                .collect(),
            explicit_kind: *explicit_kind,
        },
        TypeKind::Array(e, d) => TypeKind::Array(
            Box::new(rename_type_inner(e, tnames, cnames, prefix)),
            rename_dim(d, cnames, prefix),
        ),
        TypeKind::Simd(e, d) => TypeKind::Simd(
            Box::new(rename_type_inner(e, tnames, cnames, prefix)),
            rename_dim(d, cnames, prefix),
        ),
        TypeKind::Tuple(es) => TypeKind::Tuple(
            es.iter()
                .map(|e| rename_type_inner(e, tnames, cnames, prefix))
                .collect(),
        ),
        TypeKind::Slice(e) => {
            TypeKind::Slice(Box::new(rename_type_inner(e, tnames, cnames, prefix)))
        }
        other => other.clone(),
    };
    TypeExpr {
        secret: ty.secret,
        kind,
    }
}

fn rename_arg(arg: &GenericArg, params: &[GenericParam], prefix: &str) -> GenericArg {
    let tnames: HashSet<&str> = params
        .iter()
        .filter(|p| matches!(p.kind, GenericParamKind::Type { .. }))
        .map(|p| p.name.text.as_str())
        .collect();
    let cnames: HashSet<&str> = params
        .iter()
        .filter(|p| matches!(p.kind, GenericParamKind::Const))
        .map(|p| p.name.text.as_str())
        .collect();
    rename_arg_inner(arg, &tnames, &cnames, prefix)
}

fn rename_arg_inner(
    arg: &GenericArg,
    tnames: &HashSet<&str>,
    cnames: &HashSet<&str>,
    prefix: &str,
) -> GenericArg {
    match arg {
        GenericArg::Type(t) => GenericArg::Type(rename_type_inner(t, tnames, cnames, prefix)),
        GenericArg::Const(d) => GenericArg::Const(rename_dim(d, cnames, prefix)),
        GenericArg::Hole => GenericArg::Hole,
    }
}

fn rename_dim(dim: &ConstArgExpr, cnames: &HashSet<&str>, prefix: &str) -> ConstArgExpr {
    match dim {
        ConstArgExpr::Param(n) if cnames.contains(n.as_str()) => {
            ConstArgExpr::Param(format!("{prefix}{n}"))
        }
        _ => dim.clone(),
    }
}

fn resolve_tvar(ty: &TypeExpr, tmap: &HashMap<String, TypeExpr>) -> TypeExpr {
    let mut cur = ty.clone();
    let mut secret = false;
    for _ in 0..64 {
        secret |= cur.secret;
        if let TypeKind::Param(name) = &cur.kind
            && let Some(next) = tmap.get(name)
        {
            cur = next.clone();
            continue;
        }
        break;
    }
    cur.secret |= secret;
    cur
}

fn occurs_tvar(var: &str, ty: &TypeExpr, tmap: &HashMap<String, TypeExpr>) -> bool {
    let ty = resolve_tvar(ty, tmap);
    match &ty.kind {
        TypeKind::Param(n) => n == var,
        TypeKind::Named { args, .. } => args.iter().any(|a| match a {
            GenericArg::Type(t) => occurs_tvar(var, t, tmap),
            _ => false,
        }),
        TypeKind::Array(e, _) | TypeKind::Simd(e, _) | TypeKind::Slice(e) => {
            occurs_tvar(var, e, tmap)
        }
        TypeKind::Tuple(es) => es.iter().any(|e| occurs_tvar(var, e, tmap)),
        _ => false,
    }
}

fn sym_unify_type(
    a: &TypeExpr,
    b: &TypeExpr,
    tmap: &mut HashMap<String, TypeExpr>,
    cmap: &mut HashMap<String, ConstArgExpr>,
) -> bool {
    let a = resolve_tvar(a, tmap);
    let b = resolve_tvar(b, tmap);
    match (&a.kind, &b.kind) {
        (TypeKind::Param(va), TypeKind::Param(vb)) if va == vb => a.secret == b.secret,
        (TypeKind::Param(va), _) => {
            if (a.secret && !b.secret) || occurs_tvar(va, &b, tmap) {
                return false;
            }
            let mut val = b;
            if a.secret {
                val.secret = false;
            }
            tmap.insert(va.clone(), val);
            true
        }
        (_, TypeKind::Param(vb)) => {
            if (b.secret && !a.secret) || occurs_tvar(vb, &a, tmap) {
                return false;
            }
            let mut val = a;
            if b.secret {
                val.secret = false;
            }
            tmap.insert(vb.clone(), val);
            true
        }
        _ => {
            if a.secret != b.secret {
                return false;
            }
            match (&a.kind, &b.kind) {
                (TypeKind::Scalar(x), TypeKind::Scalar(y)) => x == y,
                (
                    TypeKind::Named {
                        name: na, args: aa, ..
                    },
                    TypeKind::Named {
                        name: nb, args: ba, ..
                    },
                ) => {
                    na == nb
                        && aa.len() == ba.len()
                        && aa
                            .iter()
                            .zip(ba)
                            .all(|(x, y)| sym_unify_arg(x, y, tmap, cmap))
                }
                (TypeKind::Array(ea, da), TypeKind::Array(eb, db))
                | (TypeKind::Simd(ea, da), TypeKind::Simd(eb, db)) => {
                    sym_unify_type(ea, eb, tmap, cmap) && sym_unify_dim(da, db, cmap)
                }
                (TypeKind::Tuple(ea), TypeKind::Tuple(eb)) => {
                    ea.len() == eb.len()
                        && ea
                            .iter()
                            .zip(eb)
                            .all(|(x, y)| sym_unify_type(x, y, tmap, cmap))
                }
                (TypeKind::Slice(ea), TypeKind::Slice(eb)) => sym_unify_type(ea, eb, tmap, cmap),
                _ => false,
            }
        }
    }
}

fn sym_unify_arg(
    a: &GenericArg,
    b: &GenericArg,
    tmap: &mut HashMap<String, TypeExpr>,
    cmap: &mut HashMap<String, ConstArgExpr>,
) -> bool {
    match (a, b) {
        (GenericArg::Type(x), GenericArg::Type(y)) => sym_unify_type(x, y, tmap, cmap),
        (GenericArg::Const(x), GenericArg::Const(y)) => sym_unify_dim(x, y, cmap),
        _ => false,
    }
}

fn resolve_cvar(d: &ConstArgExpr, cmap: &HashMap<String, ConstArgExpr>) -> ConstArgExpr {
    let mut cur = d.clone();
    for _ in 0..64 {
        if let ConstArgExpr::Param(name) = &cur
            && let Some(next) = cmap.get(name)
        {
            cur = next.clone();
            continue;
        }
        break;
    }
    cur
}

fn sym_unify_dim(
    a: &ConstArgExpr,
    b: &ConstArgExpr,
    cmap: &mut HashMap<String, ConstArgExpr>,
) -> bool {
    let a = resolve_cvar(a, cmap);
    let b = resolve_cvar(b, cmap);
    match (&a, &b) {
        (ConstArgExpr::Param(va), ConstArgExpr::Param(vb)) if va == vb => true,
        (ConstArgExpr::Param(va), _) => {
            cmap.insert(va.clone(), b);
            true
        }
        (_, ConstArgExpr::Param(vb)) => {
            cmap.insert(vb.clone(), a);
            true
        }
        (ConstArgExpr::Value(x), ConstArgExpr::Value(y)) => x == y,
        (ConstArgExpr::Raw(x), ConstArgExpr::Raw(y)) => x == y,
        _ => false,
    }
}
