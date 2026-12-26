//! Multi-word (8-byte, `2 x i32`) struct-embedded read-only field slices
//! (`load ptr` + sibling `i32` length word, `[8 x i8]` element GEPs, `phi ptr`
//! joins, and `+0`/`+4` `load i32, align 4` field loads, #1488).
//!
//! Each validated 8-byte field slice binds to a virtual read-only `i32` slice
//! array of `2 * cap` words (`bytes = cap * 8`, requiring `cap < 2^29`), with
//! `[8 x i8]` element GEPs lowered to `shl i32 %j, 1`, `phi ptr` lowered to an
//! `i32` word-offset `phi`, and `+4` byte field GEPs lowered to `add i32 %p, 1`.

use crate::error::Error;
use crate::llvm::{Bin, Inst, Op, Operand, Phi};
use crate::parse::{Open, Reader, parts};
use crate::slice_field_guard::{RawBlk, ptr_local, strip_gep_flags};
use crate::slice_field_wide_guard::{build_non_panic_cfg, verify_wide_uses_and_guards};
use std::collections::{HashMap, HashSet};

/// Lowered element step for an `[8 x i8]` GEP on a base pointer.
#[derive(Clone, Debug)]
pub(super) enum ElemStep {
    Dyn(String),
    Const(u32),
}

/// Element-level word-offset source feeding a constant `+0`/`+4` field GEP.
#[derive(Clone, Debug)]
pub(super) enum FieldSrc {
    Const(u32),
    Local(String),
}

#[derive(Clone, Debug)]
pub(super) enum ArmIdx {
    Const(u32),
    Dyn(String),
}

#[derive(Clone, Debug)]
pub(super) enum PtrElem {
    Direct(ArmIdx),
    Joined(String),
}

#[derive(Clone, Debug)]
pub(super) enum PtrKind {
    Base,
    Elem(ElemStep),
    Phi(Vec<(String, String, ArmIdx, usize, usize)>),
    Field { src: FieldSrc, word_delta: u32 },
}

#[derive(Clone, Debug)]
pub(super) struct PtrInfo {
    pub(super) def_blk: usize,
    pub(super) byte_off: u32,
    pub(super) elem: PtrElem,
    pub(super) kind: PtrKind,
}

impl PtrInfo {
    fn as_field_src(&self, self_name: &str) -> FieldSrc {
        match &self.kind {
            PtrKind::Base => FieldSrc::Const(0),
            PtrKind::Elem(ElemStep::Const(w)) => FieldSrc::Const(*w),
            PtrKind::Elem(ElemStep::Dyn(_)) | PtrKind::Phi(_) => {
                FieldSrc::Local(self_name.to_string())
            }
            PtrKind::Field { src, word_delta } => match (src, *word_delta) {
                (FieldSrc::Const(c), d) => FieldSrc::Const(c + d),
                (FieldSrc::Local(s), 0) => FieldSrc::Local(s.clone()),
                (FieldSrc::Local(_), _) => FieldSrc::Local(self_name.to_string()),
            },
        }
    }
}

/// Lowering state for validated 8-byte read-only field slices.
#[derive(Debug, Default)]
pub(crate) struct State {
    active: bool,
    bases: HashMap<String, usize>,
    elem_geps: HashMap<String, (usize, ElemStep)>,
    pub(super) phi_ptrs: HashMap<String, (usize, Vec<(String, String)>)>,
    field_geps: HashMap<String, (usize, FieldSrc, u32)>,
}

impl State {
    fn word_off(&self, ptr: &str) -> Option<(usize, Operand)> {
        if let Some(&virt) = self.bases.get(ptr) {
            return Some((virt, Operand::Const(0)));
        }
        if let Some((virt, step)) = self.elem_geps.get(ptr) {
            return Some((
                *virt,
                match step {
                    ElemStep::Dyn(_) => Operand::Local(ptr.to_string()),
                    ElemStep::Const(w) => Operand::Const(*w),
                },
            ));
        }
        if let Some((virt, _)) = self.phi_ptrs.get(ptr) {
            return Some((*virt, Operand::Local(ptr.to_string())));
        }
        if let Some((virt, src, delta)) = self.field_geps.get(ptr) {
            let op = match (src, *delta) {
                (FieldSrc::Const(c), d) => Operand::Const(c + d),
                (FieldSrc::Local(s), 0) => Operand::Local(s.clone()),
                (FieldSrc::Local(_), _) => Operand::Local(ptr.to_string()),
            };
            return Some((*virt, op));
        }
        None
    }

    /// Lower one wide field-slice `load ptr`, `[8 x i8]` / `+4` `getelementptr`,
    /// `phi ptr`, or `load i32` instruction; returns `Ok(false)` otherwise.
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
        let Some((lhs, rhs)) = s.split_once(" = ") else {
            return Ok(false);
        };
        let Some(name) = lhs.strip_prefix('%').map(|n| n.trim_matches('"')) else {
            return Ok(false);
        };
        let (op, rest) = rhs.trim().split_once(' ').unwrap_or((rhs.trim(), ""));
        match op {
            "load" => {
                let ps = parts(rest);
                let [ty, p, ..] = ps.as_slice() else {
                    return Ok(false);
                };
                if ty.trim() == "ptr" && self.bases.contains_key(name) {
                    return Ok(true);
                }
                let Some(q) = ptr_local(p) else {
                    return Ok(false);
                };
                let Some((virt, idx)) = self.word_off(q) else {
                    return Ok(false);
                };
                let w = r.ty(line, Some(ty))?;
                mem.record_slice_load(r, line, virt, w)?;
                b.insts.push(Inst {
                    name: name.to_string(),
                    width: w,
                    arg_width: 32,
                    op: Op::Load(virt, 0, idx),
                    line,
                });
                Ok(true)
            }
            "getelementptr" => {
                if let Some((_, step)) = self.elem_geps.get(name) {
                    if let ElemStep::Dyn(ix) = step {
                        b.insts.push(Inst {
                            name: name.to_string(),
                            width: 32,
                            arg_width: 32,
                            op: Op::Bin(Bin::Shl, Operand::Local(ix.clone()), Operand::Const(1)),
                            line,
                        });
                    }
                    return Ok(true);
                }
                if let Some((_, src, delta)) = self.field_geps.get(name) {
                    if let (FieldSrc::Local(s), 1) = (src, *delta) {
                        b.insts.push(Inst {
                            name: name.to_string(),
                            width: 32,
                            arg_width: 32,
                            op: Op::Bin(Bin::Add, Operand::Local(s.clone()), Operand::Const(1)),
                            line,
                        });
                    }
                    return Ok(true);
                }
                Ok(false)
            }
            "phi" => {
                let Some((_, pairs)) = self.phi_ptrs.get(name) else {
                    return Ok(false);
                };
                let mut incoming = Vec::with_capacity(pairs.len());
                for (val, lbl) in pairs {
                    let (_, op) = self.word_off(val).ok_or_else(|| {
                        r.unsupported(line, format!("invalid `phi ptr` incoming `%{val}`"))
                    })?;
                    incoming.push((op, lbl.clone()));
                }
                b.phis.push(Phi {
                    name: name.to_string(),
                    width: 32,
                    incoming,
                    line,
                });
                Ok(true)
            }
            _ => Ok(false),
        }
    }
}

pub(super) fn parse_phi_ptr(rhs: &str) -> Option<Vec<(&str, &str)>> {
    let rest = rhs.strip_prefix("phi ")?.trim_start();
    let open = rest.find('[')?;
    if rest[..open].trim() != "ptr" {
        return None;
    }
    let mut out = Vec::new();
    for entry in parts(&rest[open..]) {
        let inner = entry.trim().strip_prefix('[')?.strip_suffix(']')?;
        let [v, l] = parts(inner)[..] else {
            return None;
        };
        let lbl = l.trim().strip_prefix('%')?.trim_matches('"');
        out.push((v.trim(), lbl));
    }
    (!out.is_empty()).then_some(out)
}

/// Validate an 8-byte (`2 x i32`) read-only field slice and populate `state`.
#[allow(clippy::too_many_arguments)]
pub(super) fn analyze_wide(
    r: &Reader,
    def_line: usize,
    blocks: &[RawBlk<'_>],
    panic_set: &HashSet<usize>,
    icmps: &HashMap<String, (&str, &str, &str, &str)>,
    (key, l_off, cap, len_ssa, virt): (&str, u32, u32, &str, usize),
    ptr_loads: &[(usize, String)],
    state: &mut State,
) -> Result<u32, Error> {
    let Some(bytes) = cap.checked_mul(8) else {
        return Err(r.unsupported(
            def_line,
            format!("field-slice capacity {cap} * 8 bytes for `%{key}` reaches 2^32"),
        ));
    };
    let (label_to_idx, succs) = build_non_panic_cfg(blocks, panic_set);
    let mut derived: HashMap<String, PtrInfo> = HashMap::new();
    for (bi, name) in ptr_loads {
        derived.insert(
            name.clone(),
            PtrInfo {
                def_blk: *bi,
                byte_off: 0,
                elem: PtrElem::Direct(ArmIdx::Const(0)),
                kind: PtrKind::Base,
            },
        );
    }
    loop {
        let before = derived.len();
        for (bi, blk) in blocks.iter().enumerate() {
            for &(ln, t) in &blk.insts {
                let Some((lhs, rhs)) = t.split_once(" = ") else {
                    continue;
                };
                let Some(name) = lhs.strip_prefix('%').map(|n| n.trim_matches('"')) else {
                    continue;
                };
                if derived.contains_key(name) {
                    continue;
                }
                if let Some(rest) = rhs.strip_prefix("getelementptr ") {
                    let ps = parts(strip_gep_flags(rest));
                    let Some(b) = ps.get(1).and_then(|s| ptr_local(s)) else {
                        continue;
                    };
                    let Some(parent) = derived.get(b).cloned() else {
                        continue;
                    };
                    if panic_set.contains(&bi) {
                        return Err(r.unsupported(
                            ln,
                            format!("field-slice `getelementptr` `%{name}` inside a panic block"),
                        ));
                    }
                    let [ty, _, idx] = ps.as_slice() else {
                        return Err(r.unsupported(
                            ln,
                            format!(
                                "unsupported `getelementptr` arity on 8-byte field slice `%{key}`"
                            ),
                        ));
                    };
                    let Some(k) = idx.trim().strip_prefix("i32 ").map(str::trim) else {
                        return Err(r.unsupported(
                            ln,
                            format!("non-`i32` `getelementptr` index on field slice `%{key}`"),
                        ));
                    };
                    match ty.trim() {
                        "[8 x i8]" => {
                            if !matches!(parent.kind, PtrKind::Base) {
                                return Err(r.unsupported(
                                    ln,
                                    format!(
                                        "`getelementptr [8 x i8]` `%{name}` on non-base pointer `%{b}` of 8-byte field slice `%{key}`"
                                    ),
                                ));
                            }
                            let (arm, step) = if let Some(ix) =
                                k.strip_prefix('%').map(|n| n.trim_matches('"'))
                            {
                                if derived.contains_key(ix) {
                                    return Err(r.unsupported(
                                        ln,
                                        format!("disallowed use of field-slice pointer `%{ix}`"),
                                    ));
                                }
                                (ArmIdx::Dyn(ix.to_string()), ElemStep::Dyn(ix.to_string()))
                            } else if let Ok(c) = k.parse::<u32>() {
                                let w = c.checked_mul(2).ok_or_else(|| {
                                    r.unsupported(
                                        ln,
                                        format!("offset overflow on field slice `%{key}`"),
                                    )
                                })?;
                                (ArmIdx::Const(c), ElemStep::Const(w))
                            } else {
                                return Err(r.unsupported(
                                    ln,
                                    format!(
                                        "unsupported `getelementptr` index `{k}` on field slice `%{key}`"
                                    ),
                                ));
                            };
                            derived.insert(
                                name.to_string(),
                                PtrInfo {
                                    def_blk: bi,
                                    byte_off: 0,
                                    elem: PtrElem::Direct(arm),
                                    kind: PtrKind::Elem(step),
                                },
                            );
                        }
                        "i8" => {
                            let Ok(c) = k.parse::<u32>() else {
                                return Err(r.unsupported(
                                    ln,
                                    format!(
                                        "run-time `i8` `getelementptr` `%{name}` on 8-byte field slice `%{key}`"
                                    ),
                                ));
                            };
                            let Some(new_off) = parent.byte_off.checked_add(c) else {
                                return Err(r.unsupported(
                                    ln,
                                    format!("offset overflow on field slice `%{key}`"),
                                ));
                            };
                            if !matches!(new_off, 0 | 4) {
                                return Err(r.unsupported(
                                    ln,
                                    format!(
                                        "misaligned or out-of-range field offset {new_off} in `getelementptr` `%{name}` on 8-byte field slice `%{key}`"
                                    ),
                                ));
                            }
                            let src = parent.as_field_src(b);
                            let word_delta = if new_off == parent.byte_off { 0 } else { 1 };
                            derived.insert(
                                name.to_string(),
                                PtrInfo {
                                    def_blk: bi,
                                    byte_off: new_off,
                                    elem: parent.elem,
                                    kind: PtrKind::Field { src, word_delta },
                                },
                            );
                        }
                        other => {
                            return Err(r.unsupported(
                                ln,
                                format!(
                                    "unsupported `getelementptr` (`{other}`) on 8-byte field slice `%{key}`"
                                ),
                            ));
                        }
                    }
                } else if let Some(pairs) = parse_phi_ptr(rhs) {
                    let all_ready = pairs.iter().all(|(v, _)| {
                        v.strip_prefix('%')
                            .map(|n| n.trim_matches('"'))
                            .is_some_and(|n| derived.contains_key(n))
                    });
                    if !all_ready {
                        continue;
                    }
                    if panic_set.contains(&bi) {
                        return Err(
                            r.unsupported(ln, format!("`phi ptr` `%{name}` inside a panic block"))
                        );
                    }
                    let mut arms = Vec::with_capacity(pairs.len());
                    for (v, lbl) in pairs {
                        let vn = v.strip_prefix('%').expect("local").trim_matches('"');
                        let info = &derived[vn];
                        let arm_idx = match (&info.kind, &info.elem) {
                            (PtrKind::Base | PtrKind::Elem(_), PtrElem::Direct(a))
                                if info.byte_off == 0 =>
                            {
                                a.clone()
                            }
                            _ => {
                                return Err(r.unsupported(
                                    ln,
                                    format!(
                                        "invalid `phi ptr` `%{name}` on 8-byte field slice `%{key}`: incoming `%{vn}` must be a base or `[8 x i8]` element pointer"
                                    ),
                                ));
                            }
                        };
                        let Some(&pred_bi) = label_to_idx.get(lbl) else {
                            return Err(r.unsupported(
                                ln,
                                format!("`phi ptr` `%{name}` names unknown block `%{lbl}`"),
                            ));
                        };
                        if panic_set.contains(&pred_bi) {
                            return Err(r.unsupported(
                                ln,
                                format!("`phi ptr` `%{name}` incoming from panic block `%{lbl}`"),
                            ));
                        }
                        arms.push((
                            vn.to_string(),
                            lbl.to_string(),
                            arm_idx,
                            info.def_blk,
                            pred_bi,
                        ));
                    }
                    derived.insert(
                        name.to_string(),
                        PtrInfo {
                            def_blk: bi,
                            byte_off: 0,
                            elem: PtrElem::Joined(name.to_string()),
                            kind: PtrKind::Phi(arms),
                        },
                    );
                }
            }
        }
        if derived.len() == before {
            break;
        }
    }

    verify_wide_uses_and_guards(
        r,
        def_line,
        blocks,
        panic_set,
        &label_to_idx,
        &succs,
        icmps,
        &derived,
        (key, l_off, len_ssa),
    )?;

    for (name, info) in derived {
        match info.kind {
            PtrKind::Base => {
                state.bases.insert(name, virt);
            }
            PtrKind::Elem(step) => {
                state.elem_geps.insert(name, (virt, step));
            }
            PtrKind::Phi(arms) => {
                let pairs = arms.into_iter().map(|(v, l, ..)| (v, l)).collect();
                state.phi_ptrs.insert(name, (virt, pairs));
            }
            PtrKind::Field { src, word_delta } => {
                state.field_geps.insert(name, (virt, src, word_delta));
            }
        }
    }
    state.active = true;
    Ok(bytes)
}
