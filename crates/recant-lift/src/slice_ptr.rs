//! Pointer-iterator SSA values over placed read-only slices (#477):
//! `getelementptr`, `phi ptr`, `icmp eq`/`ne ptr`, and `load` lowered to
//! bounded element offsets on a unique slice base provenance.
//!
//! An offset has the width of the target's `getelementptr` index
//! (`crate::target`, #536): 64 bits on x86-64 (`i64` indexes, `zext ... to
//! i64`), 32 bits on RV32IM (`i32` indexes, `zext ... to i32`). A pointer
//! value is its base's address plus its offset; within one slice of at most
//! `2^(w-1)` bytes (`crate::slice`) the offset does not wrap, so the
//! comparison `icmp eq ptr` is the comparison of the offsets.
//!
//! Activated only when slice capacities are present and the function body
//! contains a `phi ptr` or pointer `icmp`, leaving every other function's
//! reading and certificate queries byte-for-byte unchanged.

use crate::error::Error;
use crate::llvm::{Bin, Inst, Op, Operand, Phi, Pred};
use crate::parse::{FLAGS, Open, Reader, parts};
use crate::target::Target;
use std::collections::{HashMap, HashSet};

/// Slice-pointer provenance state for a function body.
#[derive(Debug, Default)]
pub(crate) struct State {
    active: bool,
    bases: HashSet<String>,
    slice_names: HashMap<usize, String>,
    prov: HashMap<String, (usize, u32)>,
    /// The `zext` values to the index type: run-time indexes of `crate::memory`.
    zext: HashSet<String>,
    /// The width of an offset: the target's index width (64 or 32).
    width: u32,
}

impl State {
    /// Analyze `body_lines` (`body_lines[0]` is `define ...` at 1-based
    /// `def_line`) for slice-pointer provenance over `slice_arrays`
    /// `(param_name, array_idx, elem_bytes)`.
    pub(crate) fn analyze(
        r: &Reader,
        def_line: usize,
        body_lines: &[&str],
        slice_arrays: &[(String, usize, u32)],
    ) -> Result<Self, Error> {
        if slice_arrays.is_empty() || !uses_ptr_ssa(body_lines) {
            return Ok(Self::default());
        }
        let index = r.target.index();
        let mut bases = HashSet::new();
        let mut slice_names = HashMap::new();
        let mut prov = HashMap::new();
        for (name, arr, eb) in slice_arrays {
            bases.insert(name.clone());
            slice_names.insert(*arr, name.clone());
            prov.insert(name.clone(), (*arr, *eb));
        }
        let mut zext = HashSet::new();
        let mut geps = Vec::new();
        let mut phis = Vec::new();
        for (k, raw) in body_lines.iter().enumerate().skip(1) {
            let line = def_line + k;
            // a line the reader refuses (`crate::line`) is read as no line here
            let s = crate::line::text(raw).unwrap_or_default().trim();
            let Some((lhs, rhs)) = s.split_once(" = ") else {
                continue;
            };
            if !lhs.starts_with('%') {
                continue;
            }
            let name = lhs[1..].trim_matches('"').to_string();
            let rhs = rhs.trim();
            let (op, rest) = rhs.split_once(' ').unwrap_or((rhs, ""));
            if op == "zext"
                && let Some(to) = rest.trim_end().rsplit_once(" to ")
                && to.1 == index
            {
                zext.insert(name);
            } else if op == "getelementptr" {
                geps.push((line, name, rest.to_string()));
            } else if op == "phi" && is_phi_ptr(rest) {
                phis.push((line, name, parse_phi_pairs(r, line, rest)?));
            }
        }
        let mut changed = true;
        while changed {
            changed = false;
            for (_, name, rest) in &geps {
                if prov.contains_key(name) {
                    continue;
                }
                if let Some((base, idx_loc)) = gep_base_and_idx(rest, r.target)
                    && !(bases.contains(base) && idx_loc.is_some_and(|ix| zext.contains(ix)))
                    && let Some(&info) = prov.get(base)
                {
                    prov.insert(name.clone(), info);
                    changed = true;
                }
            }
            for (line, name, pairs) in &phis {
                let mut resolved = prov.get(name).copied();
                for (val, _) in pairs {
                    let Some(inc) = val.strip_prefix('%').map(|v| v.trim_matches('"')) else {
                        return Err(r.unsupported(
                            *line,
                            format!("pointer `phi` `%{name}` with non-local operand `{val}`"),
                        ));
                    };
                    if let Some(&got) = prov.get(inc) {
                        if let Some(prev) = resolved {
                            if prev.0 != got.0 {
                                return Err(r.unsupported(
                                    *line,
                                    format!(
                                        "pointer `phi` `%{name}` joins distinct slice bases `%{}` and `%{}`",
                                        slice_names[&prev.0], slice_names[&got.0]
                                    ),
                                ));
                            }
                        } else {
                            resolved = Some(got);
                        }
                    }
                }
                if !prov.contains_key(name)
                    && let Some(info) = resolved
                {
                    prov.insert(name.clone(), info);
                    changed = true;
                }
            }
        }
        for (line, name, pairs) in &phis {
            let Some(&target) = prov.get(name) else {
                return Err(r.unsupported(
                    *line,
                    format!("pointer `phi` `%{name}` has no slice base provenance"),
                ));
            };
            for (val, _) in pairs {
                let inc = val[1..].trim_matches('"');
                match prov.get(inc) {
                    Some(&got) if got.0 == target.0 => {}
                    Some(&got) => {
                        return Err(r.unsupported(
                            *line,
                            format!(
                                "pointer `phi` `%{name}` joins distinct slice bases `%{}` and `%{}`",
                                slice_names[&target.0], slice_names[&got.0]
                            ),
                        ));
                    }
                    None => {
                        return Err(r.unsupported(
                            *line,
                            format!(
                                "pointer `phi` `%{name}` incoming `%{inc}` is not derived from slice `%{}`",
                                slice_names[&target.0]
                            ),
                        ));
                    }
                }
            }
        }
        Ok(Self {
            active: true,
            bases,
            slice_names,
            prov,
            zext,
            width: r.target.index_bits(),
        })
    }

    fn off(&self, local: &str) -> Operand {
        if self.bases.contains(local) {
            Operand::Const(0)
        } else {
            Operand::Local(local.to_string())
        }
    }

    /// Lower instruction `s` when it is a slice-pointer `phi`, `getelementptr`,
    /// `icmp`, `load`, or refused `store`.
    pub(crate) fn line(
        &self,
        r: &Reader,
        mem: &mut crate::memory::Reading<'_>,
        line: usize,
        s: &str,
        b: &mut Open,
    ) -> Result<bool, Error> {
        if !self.active {
            return Ok(false);
        }
        let (name, rhs) = match s.split_once(" = ") {
            Some((n, x)) if n.starts_with('%') => (n[1..].trim_matches('"').to_string(), x.trim()),
            _ => (String::new(), s),
        };
        let (op, rest) = rhs.split_once(' ').unwrap_or((rhs, ""));
        match op {
            "phi" if !name.is_empty() && is_phi_ptr(rest) => {
                let pairs = parse_phi_pairs(r, line, rest)?;
                let incoming = pairs
                    .into_iter()
                    .map(|(v, lbl)| (self.off(v[1..].trim_matches('"')), lbl))
                    .collect();
                b.phis.push(Phi {
                    name,
                    width: self.width,
                    incoming,
                    line,
                });
                Ok(true)
            }
            "getelementptr" if !name.is_empty() && self.prov.contains_key(&name) => {
                let &(arr, eb) = &self.prov[&name];
                let sname = &self.slice_names[&arr];
                let ps = parts(strip_gep_flags(rest));
                let [ty, base, k] = ps.as_slice() else {
                    return Err(r.unsupported(
                        line,
                        format!(
                            "`getelementptr` `%{name}` on slice `%{sname}` with unsupported arity"
                        ),
                    ));
                };
                let stride = gep_stride(ty).ok_or_else(|| {
                    r.unsupported(
                        line,
                        format!("`getelementptr` of type `{ty}` on slice `%{sname}`"),
                    )
                })?;
                let base_loc = ptr_local(base)
                    .ok_or_else(|| r.syntax(line, "expected `%base` pointer operand"))?;
                let k_val = r.target.after_index(k.trim()).ok_or_else(|| {
                    r.unsupported(
                        line,
                        format!(
                            "`getelementptr` index `{k}` on slice `%{sname}` (expected `{}`)",
                            r.target.index()
                        ),
                    )
                })?;
                let step = if let Some(loc) = k_val.trim().strip_prefix('%') {
                    let loc = loc.trim_matches('"');
                    if self.zext.contains(loc) {
                        return Err(r.unsupported(
                            line,
                            format!(
                                "`zext` index `%{loc}` into derived slice pointer `%{base_loc}`"
                            ),
                        ));
                    }
                    if stride != eb {
                        return Err(r.unsupported(
                            line,
                            format!(
                                "run-time step of {stride} bytes on {eb}-byte slice `%{sname}`"
                            ),
                        ));
                    }
                    Operand::Local(loc.to_string())
                } else {
                    let c = k_val.trim().parse::<u32>().map_err(|_| {
                        r.unsupported(
                            line,
                            format!("pointer step `{k}` on slice `%{sname}` outside `0..2^32`"),
                        )
                    })?;
                    let bytes = stride.checked_mul(c).ok_or_else(|| {
                        r.unsupported(
                            line,
                            format!("a pointer into `%{sname}` at an offset of 2^32 bytes or more"),
                        )
                    })?;
                    if !bytes.is_multiple_of(eb) {
                        return Err(r.unsupported(
                            line,
                            format!(
                                "misaligned step of {bytes} bytes on {eb}-byte slice `%{sname}`"
                            ),
                        ));
                    }
                    Operand::Const(bytes / eb)
                };
                b.insts.push(Inst {
                    name,
                    width: self.width,
                    arg_width: self.width,
                    op: Op::Bin(Bin::Add, self.off(base_loc), step),
                    line,
                });
                Ok(true)
            }
            "icmp" if !name.is_empty() && is_icmp_ptr(rest) => {
                let [lhs, rhs_op] = parts(rest)[..] else {
                    return Err(r.syntax(line, "expected two operands"));
                };
                if lhs.split_whitespace().any(|t| FLAGS.contains(&t)) {
                    return Err(
                        r.unsupported(line, format!("flagged pointer `icmp` `%{name}` (`{lhs}`)"))
                    );
                }
                let mut toks = lhs.split_whitespace();
                let pred_tok = toks.next().unwrap_or_default();
                let ty_tok = toks.next().unwrap_or_default();
                let op1 = toks.collect::<Vec<_>>().join(" ");
                debug_assert_eq!(ty_tok, "ptr");
                let p = match pred_tok {
                    "eq" => Pred::Eq,
                    "ne" => Pred::Ne,
                    _ => {
                        return Err(r.unsupported(
                            line,
                            format!(
                                "pointer `icmp {pred_tok}` in `%{name}` (only `eq` and `ne` on same-base slice pointers are supported)"
                            ),
                        ));
                    }
                };
                let (Some(n1), Some(n2)) = (
                    op1.trim().strip_prefix('%').map(|s| s.trim_matches('"')),
                    rhs_op.trim().strip_prefix('%').map(|s| s.trim_matches('"')),
                ) else {
                    return Err(r.unsupported(
                        line,
                        format!(
                            "pointer `icmp` `%{name}` with non-local operand (`{op1}`, `{rhs_op}`)"
                        ),
                    ));
                };
                match (self.prov.get(n1), self.prov.get(n2)) {
                    (Some(&(a1, _)), Some(&(a2, _))) if a1 == a2 => {
                        b.insts.push(Inst {
                            name,
                            width: 1,
                            arg_width: self.width,
                            op: Op::Icmp(p, self.off(n1), self.off(n2)),
                            line,
                        });
                        Ok(true)
                    }
                    (Some(&(a1, _)), Some(&(a2, _))) => Err(r.unsupported(
                        line,
                        format!(
                            "pointer `icmp` `%{name}` compares distinct slice bases `%{}` and `%{}`",
                            self.slice_names[&a1], self.slice_names[&a2]
                        ),
                    )),
                    _ => Err(r.unsupported(
                        line,
                        format!("pointer `icmp` `%{name}` on non-slice pointer (`%{n1}`, `%{n2}`)"),
                    )),
                }
            }
            "load" if !name.is_empty() => {
                let ps = parts(rest);
                let [ty, p, ..] = ps.as_slice() else {
                    return Ok(false);
                };
                let Some(q) = ptr_local(p) else {
                    return Ok(false);
                };
                let Some(&(arr, _)) = self.prov.get(q) else {
                    return Ok(false);
                };
                let w = r.ty(line, Some(ty))?;
                mem.record_slice_load(r, line, arr, w)?;
                b.insts.push(Inst {
                    name,
                    width: w,
                    arg_width: self.width,
                    op: Op::Load(arr, 0, self.off(q)),
                    line,
                });
                Ok(true)
            }
            "store" => {
                let ps = parts(rest);
                let [_, p, ..] = ps.as_slice() else {
                    return Ok(false);
                };
                if let Some(q) = ptr_local(p)
                    && let Some(&(arr, _)) = self.prov.get(q)
                {
                    return Err(mem.store_slice(r, line, arr));
                }
                Ok(false)
            }
            _ => Ok(false),
        }
    }
}

fn uses_ptr_ssa(body_lines: &[&str]) -> bool {
    body_lines.iter().skip(1).any(|raw| {
        let s = crate::line::text(raw).unwrap_or_default().trim();
        let Some((lhs, rhs)) = s.split_once(" = ") else {
            return false;
        };
        if !lhs.starts_with('%') {
            return false;
        }
        let rhs = rhs.trim();
        let (op, rest) = rhs.split_once(' ').unwrap_or((rhs, ""));
        (op == "phi" && is_phi_ptr(rest)) || (op == "icmp" && is_icmp_ptr(rest))
    })
}

fn is_phi_ptr(rest: &str) -> bool {
    let open = rest.find('[').unwrap_or(rest.len());
    rest[..open].trim() == "ptr"
}

fn is_icmp_ptr(rest: &str) -> bool {
    parts(rest)
        .first()
        .and_then(|lhs| lhs.split_whitespace().filter(|t| !FLAGS.contains(t)).nth(1))
        == Some("ptr")
}

fn strip_gep_flags(mut rest: &str) -> &str {
    loop {
        rest = rest.trim_start();
        if let Some(r) = rest
            .strip_prefix("inbounds ")
            .or_else(|| rest.strip_prefix("nuw "))
        {
            rest = r;
        } else {
            return rest;
        }
    }
}

fn gep_stride(ty: &str) -> Option<u32> {
    match ty.trim() {
        "i8" => Some(1),
        t => t
            .strip_prefix('[')
            .and_then(|t| t.strip_suffix(" x i8]"))
            .and_then(|n| n.trim().parse::<u32>().ok()),
    }
}

fn ptr_local(s: &str) -> Option<&str> {
    s.trim()
        .strip_prefix("ptr")?
        .trim()
        .strip_prefix('%')
        .map(|q| q.trim_matches('"'))
}

fn gep_base_and_idx(rest: &str, target: Target) -> Option<(&str, Option<&str>)> {
    let ps = parts(strip_gep_flags(rest));
    let base = ptr_local(ps.get(1)?)?;
    let idx = if ps.len() == 3 {
        target
            .after_index(ps[2].trim())
            .and_then(|s| s.trim().strip_prefix('%'))
            .map(|s| s.trim_matches('"'))
    } else {
        None
    };
    Some((base, idx))
}

fn parse_phi_pairs(r: &Reader, line: usize, rest: &str) -> Result<Vec<(String, String)>, Error> {
    let open = rest
        .find('[')
        .ok_or_else(|| r.syntax(line, "expected `[`"))?;
    let mut out = Vec::new();
    for p in parts(&rest[open..]) {
        let inner = p.trim().trim_start_matches('[').trim_end_matches(']');
        let [v, l] = parts(inner)[..] else {
            return Err(r.syntax(line, "malformed phi entry"));
        };
        let l = l
            .trim()
            .strip_prefix('%')
            .ok_or_else(|| r.syntax(line, "expected `%label`"))?;
        out.push((v.trim().to_string(), l.trim_matches('"').to_string()));
    }
    Ok(out)
}
