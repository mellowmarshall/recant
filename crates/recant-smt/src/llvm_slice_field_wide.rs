//! Independent checker reading of multi-word (8-byte, `2 x i32`)
//! struct-embedded read-only field slices (`crate::llvm_slice_field`, #1488).
//!
//! Written apart from `recant_lift::slice_field_wide` (zero shared code):
//! discovers base `load ptr`, `[8 x i8]` element GEPs, `phi ptr` joins, and
//! `+0`/`+4` byte field GEPs; delegates strict use-discipline and CFG bounds
//! verification to [`crate::llvm_slice_field_wide_guard`]; and lowers them to
//! `shl nuw` / `add nuw` / `phi i32` / `Kind::Load` over a virtual `2 * cap`
//! `i32` slice array (`bytes = cap * 8`, `cap < 2^29`).

use crate::llvm_ir::{Arg, Ins, Kind, Phi, split_top};
use crate::llvm_slice_field_guard::{Block, Cmp, bare_local, gep_body, ptr_operand};
use crate::llvm_slice_field_wide_guard::{non_panic_graph, verify_wide};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug)]
pub(super) enum Step {
    Dyn(String),
    Const(u32),
}

#[derive(Clone, Debug)]
pub(super) enum BaseSrc {
    Const(u32),
    Local(String),
}

#[derive(Clone, Debug)]
pub(super) enum IndexExpr {
    Const(u32),
    Dyn(String),
}

#[derive(Clone, Debug)]
pub(super) enum ElemOrigin {
    Direct(IndexExpr),
    Phi(String),
}

#[derive(Clone, Debug)]
pub(super) enum NodeKind {
    Base,
    Elem(Step),
    Phi(Vec<(String, String, IndexExpr, usize, usize)>),
    Field { src: BaseSrc, word_off: u32 },
}

#[derive(Clone, Debug)]
pub(super) struct PtrNode {
    pub(super) blk: usize,
    pub(super) byte_off: u32,
    pub(super) origin: ElemOrigin,
    pub(super) kind: NodeKind,
}

impl PtrNode {
    fn base_src(&self, self_name: &str) -> BaseSrc {
        match &self.kind {
            NodeKind::Base => BaseSrc::Const(0),
            NodeKind::Elem(Step::Const(w)) => BaseSrc::Const(*w),
            NodeKind::Elem(Step::Dyn(_)) | NodeKind::Phi(_) => {
                BaseSrc::Local(self_name.to_string())
            }
            NodeKind::Field { src, word_off } => match (src, *word_off) {
                (BaseSrc::Const(c), d) => BaseSrc::Const(c + d),
                (BaseSrc::Local(s), 0) => BaseSrc::Local(s.clone()),
                (BaseSrc::Local(_), _) => BaseSrc::Local(self_name.to_string()),
            },
        }
    }
}

/// Lowering table for validated 8-byte read-only field slices in `llvm_ir`.
#[derive(Debug, Default)]
pub(crate) struct WideState {
    active: bool,
    bases: BTreeMap<String, usize>,
    elem_geps: BTreeMap<String, (usize, Step)>,
    phi_ptrs: BTreeMap<String, (usize, Vec<(String, String)>)>,
    field_geps: BTreeMap<String, (usize, BaseSrc, u32)>,
}

impl WideState {
    fn offset_arg(&self, local: &str) -> Option<(usize, Arg)> {
        if let Some(&arr) = self.bases.get(local) {
            return Some((arr, Arg::Int(0)));
        }
        if let Some((arr, step)) = self.elem_geps.get(local) {
            return Some((
                *arr,
                match step {
                    Step::Dyn(_) => Arg::Local(local.to_string()),
                    Step::Const(w) => Arg::Int(u64::from(*w)),
                },
            ));
        }
        if let Some((arr, _)) = self.phi_ptrs.get(local) {
            return Some((*arr, Arg::Local(local.to_string())));
        }
        if let Some((arr, src, delta)) = self.field_geps.get(local) {
            let idx = match (src, *delta) {
                (BaseSrc::Const(c), d) => Arg::Int(u64::from(c + d)),
                (BaseSrc::Local(s), 0) => Arg::Local(s.clone()),
                (BaseSrc::Local(_), _) => Arg::Local(local.to_string()),
            };
            return Some((*arr, idx));
        }
        None
    }

    /// Lower one wide field-slice instruction; returns `Ok(false)` when not ours.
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
        let Some(n) = name else {
            return Ok(false);
        };
        match op {
            "load" => {
                let ps = split_top(tail);
                let [ty, src, ..] = ps.as_slice() else {
                    return Ok(false);
                };
                if ty.trim() == "ptr" && self.bases.contains_key(n) {
                    return Ok(true);
                }
                let Some(q) = ptr_operand(src) else {
                    return Ok(false);
                };
                let Some((arr, idx)) = self.offset_arg(q) else {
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
                        idx,
                        from: 32,
                    },
                });
                Ok(true)
            }
            "getelementptr" => {
                if let Some((_, step)) = self.elem_geps.get(n) {
                    if let Step::Dyn(ix) = step {
                        insts.push(Ins {
                            name: Some(n.to_string()),
                            width: 32,
                            kind: Kind::Bin {
                                op: "shl".to_string(),
                                flags: vec!["nuw".to_string()],
                                a: Arg::Local(ix.clone()),
                                b: Arg::Int(1),
                            },
                        });
                    }
                    return Ok(true);
                }
                if let Some((_, src, delta)) = self.field_geps.get(n) {
                    if let (BaseSrc::Local(s), 1) = (src, *delta) {
                        insts.push(Ins {
                            name: Some(n.to_string()),
                            width: 32,
                            kind: Kind::Bin {
                                op: "add".to_string(),
                                flags: vec!["nuw".to_string()],
                                a: Arg::Local(s.clone()),
                                b: Arg::Int(1),
                            },
                        });
                    }
                    return Ok(true);
                }
                Ok(false)
            }
            "phi" => {
                let Some((_, edges)) = self.phi_ptrs.get(n) else {
                    return Ok(false);
                };
                let mut incoming = Vec::with_capacity(edges.len());
                for (val, lbl) in edges {
                    let (_, arg) = self
                        .offset_arg(val)
                        .ok_or_else(|| format!("invalid `phi ptr` incoming `%{val}`"))?;
                    incoming.push((arg, lbl.clone()));
                }
                phis.push(Phi {
                    name: n.to_string(),
                    width: 32,
                    incoming,
                });
                Ok(true)
            }
            _ => Ok(false),
        }
    }
}

pub(super) fn read_phi_ptr(rhs: &str) -> Option<Vec<(&str, &str)>> {
    let tail = rhs.strip_prefix("phi ")?.trim_start();
    let open = tail.find('[')?;
    if tail[..open].trim() != "ptr" {
        return None;
    }
    let mut out = Vec::new();
    for seg in split_top(&tail[open..]) {
        let inner = seg.trim().strip_prefix('[')?.strip_suffix(']')?;
        let (v, l) = inner.split_once(',')?;
        let lbl = bare_local(l)?;
        out.push((v.trim(), lbl));
    }
    (!out.is_empty()).then_some(out)
}

/// Independently analyze and validate an 8-byte (`2 x i32`) read-only struct
/// field slice and populate `state`, returning its placed byte size (`cap * 8`).
pub(super) fn analyze_wide(
    blocks: &[Block<'_>],
    panics: &BTreeSet<usize>,
    cmps: &BTreeMap<String, Cmp<'_>>,
    (key, len_off, capacity, len_ssa, virt): (&str, u32, u32, &str, usize),
    ptr_loads: &[(usize, String)],
    state: &mut WideState,
) -> Result<u32, String> {
    let Some(bytes) = capacity.checked_mul(8) else {
        return Err(format!(
            "field-slice capacity {capacity} * 8 bytes for `%{key}` reaches 2^32"
        ));
    };
    let (idx_of, adj) = non_panic_graph(blocks, panics);
    let mut nodes: BTreeMap<String, PtrNode> = BTreeMap::new();
    for (bi, p) in ptr_loads {
        nodes.insert(
            p.clone(),
            PtrNode {
                blk: *bi,
                byte_off: 0,
                origin: ElemOrigin::Direct(IndexExpr::Const(0)),
                kind: NodeKind::Base,
            },
        );
    }
    loop {
        let count = nodes.len();
        for (bi, blk) in blocks.iter().enumerate() {
            for &(ln, s) in &blk.body {
                let Some((lhs, rhs)) = s.split_once(" = ") else {
                    continue;
                };
                let Some(def) = bare_local(lhs) else {
                    continue;
                };
                if nodes.contains_key(def) {
                    continue;
                }
                if let Some(tail) = rhs.strip_prefix("getelementptr ") {
                    let ps = split_top(gep_body(tail));
                    let Some(b) = ps.get(1).and_then(|x| ptr_operand(x)) else {
                        continue;
                    };
                    let Some(parent) = nodes.get(b).cloned() else {
                        continue;
                    };
                    if panics.contains(&bi) {
                        return Err(format!(
                            "line {ln}: field-slice `getelementptr` `%{def}` inside a panic block"
                        ));
                    }
                    let [ty, _, idx] = ps.as_slice() else {
                        return Err(format!(
                            "line {ln}: unsupported `getelementptr` arity on 8-byte field slice `%{key}`"
                        ));
                    };
                    let Some(ix_s) = idx.trim().strip_prefix("i32 ").map(str::trim) else {
                        return Err(format!(
                            "line {ln}: non-`i32` `getelementptr` index on field slice `%{key}`"
                        ));
                    };
                    match ty.trim() {
                        "[8 x i8]" => {
                            if !matches!(parent.kind, NodeKind::Base) {
                                return Err(format!(
                                    "line {ln}: `getelementptr [8 x i8]` `%{def}` on non-base pointer `%{b}` of 8-byte field slice `%{key}`"
                                ));
                            }
                            let (expr, step) = if let Some(loc) = bare_local(ix_s) {
                                if nodes.contains_key(loc) {
                                    return Err(format!(
                                        "line {ln}: disallowed use of field-slice pointer `%{loc}`"
                                    ));
                                }
                                (IndexExpr::Dyn(loc.to_string()), Step::Dyn(loc.to_string()))
                            } else if let Ok(c) = ix_s.parse::<u32>() {
                                let w = c.checked_mul(2).ok_or_else(|| {
                                    format!("line {ln}: offset overflow on field slice `%{key}`")
                                })?;
                                (IndexExpr::Const(c), Step::Const(w))
                            } else {
                                return Err(format!(
                                    "line {ln}: unsupported `getelementptr` index `{ix_s}` on field slice `%{key}`"
                                ));
                            };
                            nodes.insert(
                                def.to_string(),
                                PtrNode {
                                    blk: bi,
                                    byte_off: 0,
                                    origin: ElemOrigin::Direct(expr),
                                    kind: NodeKind::Elem(step),
                                },
                            );
                        }
                        "i8" => {
                            let Ok(c) = ix_s.parse::<u32>() else {
                                return Err(format!(
                                    "line {ln}: run-time `i8` `getelementptr` `%{def}` on 8-byte field slice `%{key}`"
                                ));
                            };
                            let Some(next_off) = parent.byte_off.checked_add(c) else {
                                return Err(format!(
                                    "line {ln}: offset overflow on field slice `%{key}`"
                                ));
                            };
                            if !matches!(next_off, 0 | 4) {
                                return Err(format!(
                                    "line {ln}: misaligned or out-of-range field offset {next_off} in `getelementptr` `%{def}` on 8-byte field slice `%{key}`"
                                ));
                            }
                            let src = parent.base_src(b);
                            let word_off = if next_off == parent.byte_off { 0 } else { 1 };
                            nodes.insert(
                                def.to_string(),
                                PtrNode {
                                    blk: bi,
                                    byte_off: next_off,
                                    origin: parent.origin,
                                    kind: NodeKind::Field { src, word_off },
                                },
                            );
                        }
                        other => {
                            return Err(format!(
                                "line {ln}: unsupported `getelementptr` (`{other}`) on 8-byte field slice `%{key}`"
                            ));
                        }
                    }
                } else if let Some(edges) = read_phi_ptr(rhs) {
                    let ready = edges
                        .iter()
                        .all(|(v, _)| bare_local(v).is_some_and(|n| nodes.contains_key(n)));
                    if !ready {
                        continue;
                    }
                    if panics.contains(&bi) {
                        return Err(format!(
                            "line {ln}: `phi ptr` `%{def}` inside a panic block"
                        ));
                    }
                    let mut arms = Vec::with_capacity(edges.len());
                    for (v, lbl) in edges {
                        let vn = bare_local(v).expect("local");
                        let node = &nodes[vn];
                        let expr = match (&node.kind, &node.origin) {
                            (NodeKind::Base | NodeKind::Elem(_), ElemOrigin::Direct(e))
                                if node.byte_off == 0 =>
                            {
                                e.clone()
                            }
                            _ => {
                                return Err(format!(
                                    "line {ln}: invalid `phi ptr` `%{def}` on 8-byte field slice `%{key}`: incoming `%{vn}` must be a base or `[8 x i8]` element pointer"
                                ));
                            }
                        };
                        let Some(&pred_bi) = idx_of.get(lbl) else {
                            return Err(format!(
                                "line {ln}: `phi ptr` `%{def}` names unknown block `%{lbl}`"
                            ));
                        };
                        if panics.contains(&pred_bi) {
                            return Err(format!(
                                "line {ln}: `phi ptr` `%{def}` incoming from panic block `%{lbl}`"
                            ));
                        }
                        arms.push((vn.to_string(), lbl.to_string(), expr, node.blk, pred_bi));
                    }
                    nodes.insert(
                        def.to_string(),
                        PtrNode {
                            blk: bi,
                            byte_off: 0,
                            origin: ElemOrigin::Phi(def.to_string()),
                            kind: NodeKind::Phi(arms),
                        },
                    );
                }
            }
        }
        if nodes.len() == count {
            break;
        }
    }

    verify_wide(
        blocks,
        panics,
        &idx_of,
        &adj,
        cmps,
        &nodes,
        (key, len_off, len_ssa),
    )?;

    for (name, node) in nodes {
        match node.kind {
            NodeKind::Base => {
                state.bases.insert(name, virt);
            }
            NodeKind::Elem(step) => {
                state.elem_geps.insert(name, (virt, step));
            }
            NodeKind::Phi(arms) => {
                let edges = arms.into_iter().map(|(v, l, ..)| (v, l)).collect();
                state.phi_ptrs.insert(name, (virt, edges));
            }
            NodeKind::Field { src, word_off } => {
                state.field_geps.insert(name, (virt, src, word_off));
            }
        }
    }
    state.active = true;
    Ok(bytes)
}
