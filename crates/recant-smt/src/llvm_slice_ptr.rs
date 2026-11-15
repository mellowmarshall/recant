//! Independent QF_BV reading of pointer-iterator SSA values over placed
//! read-only slices (#477, [`crate::llvm_slice`]): `getelementptr`, `phi ptr`,
//! `icmp eq`/`ne ptr`, and `load` lowered to element offsets on a
//! single slice base provenance, refusing cross-base joins/comparisons,
//! relational or flagged pointer comparisons, and stores.
//!
//! The offsets are words of the target's pointer width (#536,
//! [`Target::bits`]): 64 bits on x86-64, whose indexes are `i64`, 32 bits on
//! RV32IM, whose indexes are `i32`. A `zext` to that type is a run-time
//! index of `crate::llvm_mem`. A slice holds less than `2^(bits-1)` bytes
//! (`crate::llvm_slice`), so an offset into it does not wrap and two
//! pointers into one slice are equal exactly when their offsets are.
//!
//! Activated only when slice capacities are present and the function body
//! contains a `phi ptr` or pointer `icmp`, keeping every other function's
//! reading and certificate queries byte-for-byte unchanged.

use crate::llvm_ir::{Arg, Ins, Kind, Phi, split_top};
use crate::llvm_target::Target;
use std::collections::{HashMap, HashSet};

const ALL_FLAGS: [&str; 6] = ["nsw", "nuw", "exact", "disjoint", "samesign", "nneg"];

/// Slice-pointer provenance state for [`crate::llvm_ir::read_with`].
#[derive(Debug)]
pub(crate) struct State {
    active: bool,
    bases: HashSet<String>,
    slice_names: HashMap<usize, String>,
    prov: HashMap<String, (usize, u32)>,
    /// Values `zext ... to` the pointer-sized type.
    widened: HashSet<String>,
    /// The module's target.
    target: Target,
}

impl State {
    /// Analyze `body` (`define ...` at 0-based `at`) over placed
    /// `slice_arrays` `(param_name, array_idx, elem_bytes)`.
    pub(crate) fn analyze(
        (at, target): (usize, Target),
        body: &str,
        slice_arrays: &[(String, usize, u32)],
    ) -> Result<Self, String> {
        let body_lines: Vec<&str> = body.lines().collect();
        if slice_arrays.is_empty() || !uses_ptr_ssa(&body_lines) {
            return Ok(Self {
                active: false,
                bases: HashSet::new(),
                slice_names: HashMap::new(),
                prov: HashMap::new(),
                widened: HashSet::new(),
                target,
            });
        }
        let mut bases = HashSet::new();
        let mut slice_names = HashMap::new();
        let mut prov = HashMap::new();
        for (name, arr, eb) in slice_arrays {
            bases.insert(name.clone());
            slice_names.insert(*arr, name.clone());
            prov.insert(name.clone(), (*arr, *eb));
        }
        let mut widened = HashSet::new();
        let mut geps = Vec::new();
        let mut phis = Vec::new();
        for (k, raw) in body_lines.iter().enumerate().skip(1) {
            let line_no = at + k + 1;
            let s = clean_line(raw);
            let Some((lhs, rhs)) = s.split_once(" = ") else {
                continue;
            };
            if !lhs.starts_with('%') {
                continue;
            }
            let name = lhs[1..].trim_matches('"').to_string();
            let (op, tail) = rhs.trim().split_once(' ').unwrap_or((rhs.trim(), ""));
            if op == "zext" && tail.trim_end().split(" to ").last() == Some(target.usize_type()) {
                widened.insert(name);
            } else if op == "getelementptr" {
                geps.push((line_no, name, tail.to_string()));
            } else if op == "phi" && is_phi_ptr(tail) {
                let edges =
                    parse_phi_edges(tail).map_err(|e| format!("line {line_no}: {e}: `{s}`"))?;
                phis.push((line_no, name, edges));
            }
        }
        let mut changed = true;
        while changed {
            changed = false;
            for (_, name, tail) in &geps {
                if prov.contains_key(name) {
                    continue;
                }
                if let Some((base, idx_loc)) = gep_base_and_idx(tail, target)
                    && !(bases.contains(base) && idx_loc.is_some_and(|ix| widened.contains(ix)))
                    && let Some(&info) = prov.get(base)
                {
                    prov.insert(name.clone(), info);
                    changed = true;
                }
            }
            for (line_no, name, edges) in &phis {
                let mut resolved = prov.get(name).copied();
                for (val, _) in edges {
                    let Some(inc) = val.strip_prefix('%').map(|v| v.trim_matches('"')) else {
                        return Err(format!(
                            "line {line_no}: pointer `phi` `%{name}` with non-local operand `{val}`"
                        ));
                    };
                    if let Some(&got) = prov.get(inc) {
                        if let Some(prev) = resolved {
                            if prev.0 != got.0 {
                                return Err(format!(
                                    "line {line_no}: pointer `phi` `%{name}` joins distinct slice bases `%{}` and `%{}`",
                                    slice_names[&prev.0], slice_names[&got.0]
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
        for (line_no, name, edges) in &phis {
            let Some(&target) = prov.get(name) else {
                return Err(format!(
                    "line {line_no}: pointer `phi` `%{name}` has no slice base provenance"
                ));
            };
            for (val, _) in edges {
                let inc = val[1..].trim_matches('"');
                match prov.get(inc) {
                    Some(&got) if got.0 == target.0 => {}
                    Some(&got) => {
                        return Err(format!(
                            "line {line_no}: pointer `phi` `%{name}` joins distinct slice bases `%{}` and `%{}`",
                            slice_names[&target.0], slice_names[&got.0]
                        ));
                    }
                    None => {
                        return Err(format!(
                            "line {line_no}: pointer `phi` `%{name}` incoming `%{inc}` is not derived from slice `%{}`",
                            slice_names[&target.0]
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
            widened,
            target,
        })
    }

    fn off(&self, local: &str) -> Arg {
        if self.bases.contains(local) {
            Arg::Int(0)
        } else {
            Arg::Local(local.to_string())
        }
    }

    /// Read one slice-pointer `phi`, `getelementptr`, `icmp`, `load`, or
    /// refused `store` line when active.
    pub(crate) fn line(
        &self,
        mem: &mut crate::llvm_mem::Reader<'_>,
        name: Option<&str>,
        op: &str,
        tail: &str,
        (phis, insts): (&mut Vec<Phi>, &mut Vec<Ins>),
    ) -> Result<bool, String> {
        if !self.active {
            return Ok(false);
        }
        match (name, op) {
            (Some(n), "phi") if is_phi_ptr(tail) => {
                let incoming = parse_phi_edges(tail)?
                    .into_iter()
                    .map(|(v, lbl)| (self.off(v[1..].trim_matches('"')), lbl))
                    .collect();
                phis.push(Phi {
                    name: n.to_string(),
                    width: self.target.bits(),
                    incoming,
                });
                Ok(true)
            }
            (Some(n), "getelementptr") if self.prov.contains_key(n) => {
                let &(arr, eb) = &self.prov[n];
                let sname = &self.slice_names[&arr];
                let ps = split_top(strip_gep_flags(tail));
                let [ty, base, k] = ps.as_slice() else {
                    return Err(format!(
                        "`getelementptr` `%{n}` on slice `%{sname}` with unsupported arity"
                    ));
                };
                let stride = gep_stride(ty)
                    .ok_or_else(|| format!("`getelementptr` of type `{ty}` on slice `%{sname}`"))?;
                let base_loc = ptr_local(base).ok_or("expected `%base` pointer operand")?;
                let target = self.target;
                let k_val = target.sized(k).ok_or_else(|| {
                    format!(
                        "`getelementptr` index `{k}` on slice `%{sname}` (expected `{}`)",
                        target.usize_type()
                    )
                })?;
                let step = if let Some(loc) = k_val.trim().strip_prefix('%') {
                    let loc = loc.trim_matches('"');
                    if self.widened.contains(loc) {
                        return Err(format!(
                            "`zext` index `%{loc}` into derived slice pointer `%{base_loc}`"
                        ));
                    }
                    if stride != eb {
                        return Err(format!(
                            "run-time step of {stride} bytes on {eb}-byte slice `%{sname}`"
                        ));
                    }
                    Arg::Local(loc.to_string())
                } else {
                    let c = k_val.trim().parse::<u32>().map_err(|_| {
                        format!("pointer step `{k}` on slice `%{sname}` outside `0..2^32`")
                    })?;
                    let bytes = stride.checked_mul(c).ok_or_else(|| {
                        format!("a pointer into array `%{sname}` at 2^32 bytes or more")
                    })?;
                    if !bytes.is_multiple_of(eb) {
                        return Err(format!(
                            "misaligned step of {bytes} bytes on {eb}-byte slice `%{sname}`"
                        ));
                    }
                    Arg::Int(u64::from(bytes / eb))
                };
                insts.push(Ins {
                    name: Some(n.to_string()),
                    width: self.target.bits(),
                    kind: Kind::Bin {
                        op: "add".to_string(),
                        flags: Vec::new(),
                        a: self.off(base_loc),
                        b: step,
                    },
                });
                Ok(true)
            }
            (Some(n), "icmp") if is_icmp_ptr(tail) => {
                let ps = split_top(tail);
                let [lhs, rhs_op] = ps.as_slice() else {
                    return Err("icmp operands".to_string());
                };
                if lhs.split_whitespace().any(|t| ALL_FLAGS.contains(&t)) {
                    return Err(format!("flagged pointer `icmp` `%{n}` (`{lhs}`)"));
                }
                let mut toks = lhs.split_whitespace();
                let pred = toks.next().unwrap_or_default();
                let ty_tok = toks.next().unwrap_or_default();
                let op1 = toks.collect::<Vec<_>>().join(" ");
                debug_assert_eq!(ty_tok, "ptr");
                if pred != "eq" && pred != "ne" {
                    return Err(format!(
                        "pointer `icmp {pred}` in `%{n}` (only `eq` and `ne` on same-base slice pointers are in the subset)"
                    ));
                }
                let (Some(n1), Some(n2)) = (
                    op1.trim().strip_prefix('%').map(|s| s.trim_matches('"')),
                    rhs_op.trim().strip_prefix('%').map(|s| s.trim_matches('"')),
                ) else {
                    return Err(format!(
                        "pointer `icmp` `%{n}` with non-local operand (`{op1}`, `{rhs_op}`)"
                    ));
                };
                match (self.prov.get(n1), self.prov.get(n2)) {
                    (Some(&(a1, _)), Some(&(a2, _))) if a1 == a2 => {
                        insts.push(Ins {
                            name: Some(n.to_string()),
                            width: 1,
                            kind: Kind::Icmp {
                                pred: pred.to_string(),
                                samesign: false,
                                w: self.target.bits(),
                                a: self.off(n1),
                                b: self.off(n2),
                            },
                        });
                        Ok(true)
                    }
                    (Some(&(a1, _)), Some(&(a2, _))) => Err(format!(
                        "pointer `icmp` `%{n}` compares distinct slice bases `%{}` and `%{}`",
                        self.slice_names[&a1], self.slice_names[&a2]
                    )),
                    _ => Err(format!(
                        "pointer `icmp` `%{n}` on non-slice pointer (`%{n1}`, `%{n2}`)"
                    )),
                }
            }
            (Some(n), "load") => {
                let ps = split_top(tail);
                let [ty, p, ..] = ps.as_slice() else {
                    return Ok(false);
                };
                let Some(q) = ptr_local(p) else {
                    return Ok(false);
                };
                let Some(&(arr, _)) = self.prov.get(q) else {
                    return Ok(false);
                };
                let w = mem.record_slice_load(arr, ty.trim())?;
                insts.push(Ins {
                    name: Some(n.to_string()),
                    width: w,
                    kind: Kind::Load {
                        array: arr,
                        off: 0,
                        base: 0,
                        len: 0,
                        idx: self.off(q),
                        from: self.target.bits(),
                    },
                });
                Ok(true)
            }
            (_, "store") => {
                let ps = split_top(tail);
                if let Some(p) = ps.get(1)
                    && let Some(q) = ptr_local(p)
                    && let Some(&(arr, _)) = self.prov.get(q)
                {
                    return Err(format!("a store into slice `%{}`", self.slice_names[&arr]));
                }
                Ok(false)
            }
            _ => Ok(false),
        }
    }
}

/// The line as `crate::llvm_ir` reads it (`crate::llvm_tail`; a line it
/// refuses reads as nothing here, and the reading refuses it).
fn clean_line(raw: &str) -> &str {
    crate::llvm_tail::text(raw).unwrap_or_default().trim()
}

fn uses_ptr_ssa(body_lines: &[&str]) -> bool {
    body_lines.iter().skip(1).any(|raw| {
        let s = clean_line(raw);
        let Some((lhs, rhs)) = s.split_once(" = ") else {
            return false;
        };
        if !lhs.starts_with('%') {
            return false;
        }
        let (op, tail) = rhs.trim().split_once(' ').unwrap_or((rhs.trim(), ""));
        (op == "phi" && is_phi_ptr(tail)) || (op == "icmp" && is_icmp_ptr(tail))
    })
}

fn is_phi_ptr(tail: &str) -> bool {
    let open = tail.find('[').unwrap_or(tail.len());
    tail[..open].trim() == "ptr"
}

fn is_icmp_ptr(tail: &str) -> bool {
    split_top(tail).first().and_then(|lhs| {
        lhs.split_whitespace()
            .filter(|t| !ALL_FLAGS.contains(t))
            .nth(1)
    }) == Some("ptr")
}

fn strip_gep_flags(mut tail: &str) -> &str {
    loop {
        tail = tail.trim_start();
        if let Some(r) = tail
            .strip_prefix("inbounds ")
            .or_else(|| tail.strip_prefix("nuw "))
        {
            tail = r;
        } else {
            return tail;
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

fn gep_base_and_idx(tail: &str, target: Target) -> Option<(&str, Option<&str>)> {
    let ps = split_top(strip_gep_flags(tail));
    let base = ptr_local(ps.get(1)?)?;
    let idx = if ps.len() == 3 {
        target
            .sized(ps[2])
            .and_then(|s| s.trim().strip_prefix('%'))
            .map(|s| s.trim_matches('"'))
    } else {
        None
    };
    Some((base, idx))
}

fn parse_phi_edges(tail: &str) -> Result<Vec<(String, String)>, String> {
    let open = tail.find('[').ok_or("phi")?;
    split_top(&tail[open..])
        .into_iter()
        .map(|edge| {
            let inner = edge
                .trim()
                .strip_prefix('[')
                .and_then(|e| e.strip_suffix(']'))
                .ok_or_else(|| format!("phi edge `{edge}`"))?;
            let (v, l) = inner
                .split_once(',')
                .ok_or_else(|| format!("phi edge `{edge}`"))?;
            let l = l
                .trim()
                .strip_prefix('%')
                .ok_or_else(|| format!("phi label `{l}`"))?;
            Ok((v.trim().to_string(), l.trim_matches('"').to_string()))
        })
        .collect()
}
