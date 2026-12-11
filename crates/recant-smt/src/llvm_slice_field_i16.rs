//! Independent checker reading of multi-field `i16` (`align 2`)
//! struct-embedded field slices (`[10 x i8]` = `5 x i16` RO, `[8 x i8]` =
//! `4 x i16` RW/RO, #1825).
//!
//! Written apart from `recant_lift::slice_field_i16` (zero shared code):
//! discovers base `load ptr`, `[10 x i8]` / `[8 x i8]` element GEPs, and
//! even `+2*f` byte field GEPs; delegates use-discipline, `!alias.scope`, and
//! `0..umin(len_a, len_b)` loop-guard verification to
//! [`crate::llvm_slice_field_i16_guard`]; and lowers them to `mul nuw 5` /
//! `shl nuw 2` / `add nuw f` / `Kind::Load` / `Kind::Store` over virtual
//! `width = 16` slice arrays (`5 * cap` or `4 * cap` elements).

use crate::llvm_ir::{Arg, Ins, Kind, arg, split_top};
use crate::llvm_slice_field_guard::{Block, Cmp, bare_local, gep_body, ptr_operand};
use crate::llvm_slice_field_i16_guard::verify_i16;
use crate::llvm_slice_field_wide_guard::non_panic_graph;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum I16Stride {
    /// `[10 x i8]` (`5 x i16` elements, RO only).
    Five,
    /// `[8 x i8]` (`4 x i16` elements, RW or RO).
    Four,
}

impl I16Stride {
    pub(super) fn bytes(self) -> u32 {
        match self {
            Self::Five => 10,
            Self::Four => 8,
        }
    }

    pub(super) fn elems(self) -> u32 {
        match self {
            Self::Five => 5,
            Self::Four => 4,
        }
    }

    pub(super) fn gep_ty(self) -> &'static str {
        match self {
            Self::Five => "[10 x i8]",
            Self::Four => "[8 x i8]",
        }
    }
}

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
    Const,
    Dyn(String),
}

#[derive(Clone, Debug)]
pub(super) enum NodeKind {
    Base,
    Elem(Step),
    Field { src: BaseSrc, elem_delta: u32 },
}

#[derive(Clone, Debug)]
pub(super) struct I16Node {
    pub(super) blk: usize,
    pub(super) byte_off: u32,
    pub(super) elem: IndexExpr,
    pub(super) kind: NodeKind,
}

impl I16Node {
    fn base_src(&self, self_name: &str) -> BaseSrc {
        match &self.kind {
            NodeKind::Base => BaseSrc::Const(0),
            NodeKind::Elem(Step::Const(w)) => BaseSrc::Const(*w),
            NodeKind::Elem(Step::Dyn(_)) => BaseSrc::Local(self_name.to_string()),
            NodeKind::Field { src, elem_delta } => match (src, *elem_delta) {
                (BaseSrc::Const(c), d) => BaseSrc::Const(c + d),
                (BaseSrc::Local(s), 0) => BaseSrc::Local(s.clone()),
                (BaseSrc::Local(_), _) => BaseSrc::Local(self_name.to_string()),
            },
        }
    }
}

/// Lowering table for validated multi-field `i16` struct field slices.
#[derive(Debug, Default)]
pub(crate) struct I16State {
    active: bool,
    bases: BTreeMap<String, usize>,
    elem_geps: BTreeMap<String, (usize, I16Stride, Step)>,
    field_geps: BTreeMap<String, (usize, BaseSrc, u32)>,
}

impl I16State {
    fn offset_arg(&self, local: &str) -> Option<(usize, Arg)> {
        if let Some(&arr) = self.bases.get(local) {
            return Some((arr, Arg::Int(0)));
        }
        if let Some((arr, _, step)) = self.elem_geps.get(local) {
            return Some((
                *arr,
                match step {
                    Step::Dyn(_) => Arg::Local(local.to_string()),
                    Step::Const(w) => Arg::Int(u64::from(*w)),
                },
            ));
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

    /// Lower one multi-field `i16` field-slice instruction; returns `Ok(false)`
    /// when the instruction does not belong to any validated `i16` field slice.
    pub(crate) fn line(
        &self,
        mem: &mut crate::llvm_mem::Reader<'_>,
        name: Option<&str>,
        op: &str,
        tail: &str,
        insts: &mut Vec<Ins>,
    ) -> Result<bool, String> {
        if !self.active {
            return Ok(false);
        }
        if op == "store" {
            let ps = split_top(tail);
            let [val_part, dst_part, ..] = ps.as_slice() else {
                return Ok(false);
            };
            let Some(q) = ptr_operand(dst_part) else {
                return Ok(false);
            };
            let Some((arr, idx)) = self.offset_arg(q) else {
                return Ok(false);
            };
            let (ty, v) = val_part
                .trim()
                .split_once(' ')
                .ok_or_else(|| "store operand".to_string())?;
            let w = mem.record_slice_store(arr, ty.trim())?;
            insts.push(Ins {
                name: None,
                width: w,
                kind: Kind::Store {
                    array: arr,
                    off: 0,
                    base: 0,
                    len: 0,
                    idx,
                    from: 32,
                    val: arg(v.trim(), w)?,
                },
            });
            return Ok(true);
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
                if let Some((_, stride, step)) = self.elem_geps.get(n) {
                    if let Step::Dyn(ix) = step {
                        let (bin_op, imm) = match stride {
                            I16Stride::Five => ("mul", 5u64),
                            I16Stride::Four => ("shl", 2u64),
                        };
                        insts.push(Ins {
                            name: Some(n.to_string()),
                            width: 32,
                            kind: Kind::Bin {
                                op: bin_op.to_string(),
                                flags: vec!["nuw".to_string()],
                                a: Arg::Local(ix.clone()),
                                b: Arg::Int(imm),
                            },
                        });
                    }
                    return Ok(true);
                }
                if let Some((_, src, delta)) = self.field_geps.get(n) {
                    if let BaseSrc::Local(s) = src
                        && *delta > 0
                    {
                        insts.push(Ins {
                            name: Some(n.to_string()),
                            width: 32,
                            kind: Kind::Bin {
                                op: "add".to_string(),
                                flags: vec!["nuw".to_string()],
                                a: Arg::Local(s.clone()),
                                b: Arg::Int(u64::from(*delta)),
                            },
                        });
                    }
                    return Ok(true);
                }
                Ok(false)
            }
            _ => Ok(false),
        }
    }
}

/// Independently analyze and validate one multi-field `i16` struct-element
/// field slice and populate `state`, returning its placed byte size
/// (`cap * stride.bytes()`).
#[allow(clippy::too_many_arguments)]
pub(super) fn analyze_i16(
    blocks: &[Block<'_>],
    panics: &BTreeSet<usize>,
    cmps: &BTreeMap<String, Cmp<'_>>,
    raw_by_line: &BTreeMap<usize, &str>,
    scope_lists: &BTreeMap<u32, BTreeSet<u32>>,
    other_scopes: &BTreeSet<u32>,
    (key, len_off, capacity, len_ssa, virt, stride, mutable): (
        &str,
        u32,
        u32,
        &str,
        usize,
        I16Stride,
        bool,
    ),
    ptr_loads: &[(usize, String)],
    state: &mut I16State,
    claimed_stores: &mut BTreeSet<usize>,
) -> Result<u32, String> {
    if mutable && stride != I16Stride::Four {
        return Err(format!(
            "mutable field slice `%{key}` only supports `[8 x i8]` (`4 x i16`) elements"
        ));
    }
    let stride_bytes = stride.bytes();
    let stride_elems = stride.elems();
    let expected_gep = stride.gep_ty();
    let Some(bytes) = capacity.checked_mul(stride_bytes) else {
        return Err(format!(
            "field-slice capacity {capacity} * {stride_bytes} bytes for `%{key}` reaches 2^32"
        ));
    };
    let (idx_of, adj) = non_panic_graph(blocks, panics);
    let mut nodes: BTreeMap<String, I16Node> = BTreeMap::new();
    for (bi, p) in ptr_loads {
        nodes.insert(
            p.clone(),
            I16Node {
                blk: *bi,
                byte_off: 0,
                elem: IndexExpr::Const,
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
                let Some(tail) = rhs.strip_prefix("getelementptr ") else {
                    continue;
                };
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
                        "line {ln}: unsupported `getelementptr` arity on {stride_bytes}-byte `i16` field slice `%{key}`"
                    ));
                };
                let Some(ix_s) = idx.trim().strip_prefix("i32 ").map(str::trim) else {
                    return Err(format!(
                        "line {ln}: non-`i32` `getelementptr` index on field slice `%{key}`"
                    ));
                };
                match ty.trim() {
                    t if t == expected_gep => {
                        if !matches!(parent.kind, NodeKind::Base) {
                            return Err(format!(
                                "line {ln}: `getelementptr {expected_gep}` `%{def}` on non-base pointer `%{b}` of `i16` field slice `%{key}`"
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
                            let w = c.checked_mul(stride_elems).ok_or_else(|| {
                                format!("line {ln}: offset overflow on field slice `%{key}`")
                            })?;
                            (IndexExpr::Const, Step::Const(w))
                        } else {
                            return Err(format!(
                                "line {ln}: unsupported `getelementptr` index `{ix_s}` on field slice `%{key}`"
                            ));
                        };
                        nodes.insert(
                            def.to_string(),
                            I16Node {
                                blk: bi,
                                byte_off: 0,
                                elem: expr,
                                kind: NodeKind::Elem(step),
                            },
                        );
                    }
                    "i8" => {
                        let Ok(c) = ix_s.parse::<u32>() else {
                            return Err(format!(
                                "line {ln}: run-time `i8` `getelementptr` `%{def}` on {stride_bytes}-byte `i16` field slice `%{key}`"
                            ));
                        };
                        let Some(next_off) = parent.byte_off.checked_add(c) else {
                            return Err(format!(
                                "line {ln}: offset overflow on field slice `%{key}`"
                            ));
                        };
                        if !next_off.is_multiple_of(2) || next_off >= stride_bytes {
                            return Err(format!(
                                "line {ln}: misaligned or out-of-range field offset {next_off} in `getelementptr` `%{def}` on {stride_bytes}-byte `i16` field slice `%{key}`"
                            ));
                        }
                        let src = parent.base_src(b);
                        let elem_delta = (next_off - parent.byte_off) / 2;
                        nodes.insert(
                            def.to_string(),
                            I16Node {
                                blk: bi,
                                byte_off: next_off,
                                elem: parent.elem,
                                kind: NodeKind::Field { src, elem_delta },
                            },
                        );
                    }
                    other => {
                        return Err(format!(
                            "line {ln}: unsupported `getelementptr` (`{other}`) on {stride_bytes}-byte `i16` field slice `%{key}`"
                        ));
                    }
                }
            }
        }
        if nodes.len() == count {
            break;
        }
    }

    verify_i16(
        blocks,
        panics,
        (&idx_of, &adj),
        cmps,
        raw_by_line,
        scope_lists,
        other_scopes,
        &nodes,
        (key, len_off, len_ssa, stride, mutable),
        claimed_stores,
    )?;

    for (name, node) in nodes {
        match node.kind {
            NodeKind::Base => {
                state.bases.insert(name, virt);
            }
            NodeKind::Elem(step) => {
                state.elem_geps.insert(name, (virt, stride, step));
            }
            NodeKind::Field { src, elem_delta } => {
                state.field_geps.insert(name, (virt, src, elem_delta));
            }
        }
    }
    state.active = true;
    Ok(bytes)
}
