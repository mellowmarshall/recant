//! Multi-field `i16` (`align 2`) struct-embedded field slices (`[10 x i8]` =
//! `5 x i16` RO and `[8 x i8]` = `4 x i16` RW, #1825).
//!
//! Each validated `i16` field slice binds to a virtual `width = 16` slice array
//! of `(stride / 2) * cap` elements (`bytes = cap * stride`, `cap * stride <
//! 2^32`). `[10 x i8]` element GEPs lower to `mul i32 %iter, 5`, `[8 x i8]`
//! element GEPs lower to `shl i32 %iter, 2`, and `+2*f` byte field GEPs lower
//! to `add i32 %elem, f`. Mutable slices (`:mut`) also lower `store i16` into
//! `Op::Store` over the virtual slice array's shadow.

use crate::error::Error;
use crate::llvm::{Bin, Inst, Op, Operand};
use crate::parse::{Open, Reader, parts};
use crate::slice_field_guard::{RawBlk, ptr_local, strip_gep_flags};
use crate::slice_field_i16_guard::verify_i16;
use crate::slice_field_wide_guard::build_non_panic_cfg;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug)]
pub(super) enum PtrKind {
    Base,
    Elem { iter: String, fields: u32 },
    Field { base: String, elem_delta: u32 },
}

#[derive(Clone, Debug)]
pub(super) struct PtrInfo {
    pub(super) def_blk: usize,
    pub(super) byte_off: u32,
    pub(super) iter: Option<String>,
    pub(super) kind: PtrKind,
}

/// Lowering state for validated multi-field `i16` struct field slices.
#[derive(Debug, Default)]
pub(crate) struct I16State {
    active: bool,
    bases: HashMap<String, usize>,
    elem_geps: HashMap<String, (usize, u32, String)>,
    field_geps: HashMap<String, (usize, String, u32)>,
    mut_ptrs: HashSet<String>,
}

impl I16State {
    pub(super) fn owns_mut_ptr(&self, ptr: &str) -> bool {
        self.mut_ptrs.contains(ptr)
    }

    fn elem_off(&self, ptr: &str) -> Option<(usize, Operand)> {
        if let Some((virt, ..)) = self.elem_geps.get(ptr) {
            return Some((*virt, Operand::Local(ptr.to_string())));
        }
        if let Some((virt, base, delta)) = self.field_geps.get(ptr) {
            let op = if *delta == 0 {
                Operand::Local(base.clone())
            } else {
                Operand::Local(ptr.to_string())
            };
            return Some((*virt, op));
        }
        None
    }

    /// Lower one `i16` field-slice `load ptr`, `[10 x i8]`/`[8 x i8]`/`i8`
    /// `getelementptr`, `load i16`, or mutable `store i16`; returns `Ok(false)`
    /// otherwise.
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
        if let Some(rest) = s.strip_prefix("store ") {
            let ps = parts(rest);
            let [val_s, ptr_s, ..] = ps.as_slice() else {
                return Ok(false);
            };
            let Some(q) = ptr_local(ptr_s) else {
                return Ok(false);
            };
            if !self.mut_ptrs.contains(q) {
                return Ok(false);
            }
            let Some((virt, idx)) = self.elem_off(q) else {
                return Ok(false);
            };
            let (w, val) = r.typed(line, val_s)?;
            mem.record_slice_store(r, line, virt, w)?;
            b.insts.push(Inst {
                name: format!("store@{line}"),
                width: w,
                arg_width: 32,
                op: Op::Store(virt, 0, idx, val),
                line,
            });
            return Ok(true);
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
                let Some((virt, idx)) = self.elem_off(q) else {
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
                if let Some((_, fields, iter)) = self.elem_geps.get(name) {
                    let op = match *fields {
                        4 => Op::Bin(Bin::Shl, Operand::Local(iter.clone()), Operand::Const(2)),
                        5 => Op::Bin(Bin::Mul, Operand::Local(iter.clone()), Operand::Const(5)),
                        _ => {
                            return Err(r.unsupported(
                                line,
                                format!("unsupported i16 field-slice element stride {fields}"),
                            ));
                        }
                    };
                    b.insts.push(Inst {
                        name: name.to_string(),
                        width: 32,
                        arg_width: 32,
                        op,
                        line,
                    });
                    return Ok(true);
                }
                if let Some((_, base, delta)) = self.field_geps.get(name) {
                    if *delta > 0 {
                        b.insts.push(Inst {
                            name: name.to_string(),
                            width: 32,
                            arg_width: 32,
                            op: Op::Bin(
                                Bin::Add,
                                Operand::Local(base.clone()),
                                Operand::Const(*delta),
                            ),
                            line,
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

/// Validate one multi-field `i16` struct-embedded field slice (`[10 x i8]` RO
/// or `[8 x i8]` RO/RW) and populate `state`, returning placed byte length.
#[allow(clippy::too_many_arguments)]
pub(super) fn analyze_i16(
    r: &Reader,
    def_line: usize,
    blocks: &[RawBlk<'_>],
    panic_set: &HashSet<usize>,
    icmps: &HashMap<String, (&str, &str, &str, &str)>,
    raw_by_line: &HashMap<usize, &str>,
    scope_lists: &HashMap<&str, Vec<&str>>,
    other_scopes: &HashSet<String>,
    (key, l_off, cap, mutable, len_ssa, len_blk, virt): (&str, u32, u32, bool, &str, usize, usize),
    ptr_loads: &[(usize, String)],
    state: &mut I16State,
) -> Result<u32, Error> {
    if ptr_loads.len() != 1 {
        return Err(r.unsupported(
            def_line,
            format!(
                "duplicate `load ptr` for field slice `%{key}` (`%{}` and `%{}`)",
                ptr_loads[1].1, ptr_loads[0].1
            ),
        ));
    }
    let (base_blk, base_name) = &ptr_loads[0];
    let (label_to_idx, succs) = build_non_panic_cfg(blocks, panic_set);
    let mut derived: HashMap<String, PtrInfo> = HashMap::from([(
        base_name.clone(),
        PtrInfo {
            def_blk: *base_blk,
            byte_off: 0,
            iter: None,
            kind: PtrKind::Base,
        },
    )]);
    let mut stride: Option<u32> = None;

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
                let Some(rest) = rhs.strip_prefix("getelementptr ") else {
                    continue;
                };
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
                        format!("unsupported `getelementptr` arity on i16 field slice `%{key}`"),
                    ));
                };
                let Some(k) = idx.trim().strip_prefix("i32 ").map(str::trim) else {
                    return Err(r.unsupported(
                        ln,
                        format!("non-`i32` `getelementptr` index on field slice `%{key}`"),
                    ));
                };
                match ty.trim() {
                    "[10 x i8]" | "[8 x i8]" => {
                        let s = if ty.trim() == "[10 x i8]" {
                            10u32
                        } else {
                            8u32
                        };
                        if mutable && s != 8 {
                            return Err(r.unsupported(
                                ln,
                                format!(
                                    "unsupported `getelementptr` (`{}`) on mutable i16 field slice `%{key}`",
                                    ty.trim()
                                ),
                            ));
                        }
                        if !matches!(parent.kind, PtrKind::Base) {
                            return Err(r.unsupported(
                                ln,
                                format!(
                                    "`getelementptr {}` `%{name}` on non-base pointer `%{b}` of i16 field slice `%{key}`",
                                    ty.trim()
                                ),
                            ));
                        }
                        if let Some(prev) = stride
                            && prev != s
                        {
                            return Err(r.unsupported(
                                ln,
                                format!(
                                    "mixed element strides ({prev} and {s}) on i16 field slice `%{key}`"
                                ),
                            ));
                        }
                        stride = Some(s);
                        let Some(ix) = k.strip_prefix('%').map(|n| n.trim_matches('"')) else {
                            return Err(r.unsupported(
                                ln,
                                format!(
                                    "unsupported `getelementptr` index `{k}` on i16 field slice `%{key}`"
                                ),
                            ));
                        };
                        if derived.contains_key(ix) {
                            return Err(r.unsupported(
                                ln,
                                format!("disallowed use of field-slice pointer `%{ix}`"),
                            ));
                        }
                        derived.insert(
                            name.to_string(),
                            PtrInfo {
                                def_blk: bi,
                                byte_off: 0,
                                iter: Some(ix.to_string()),
                                kind: PtrKind::Elem {
                                    iter: ix.to_string(),
                                    fields: s / 2,
                                },
                            },
                        );
                    }
                    "i8" => {
                        let Some(s) = stride else {
                            return Err(r.unsupported(
                                ln,
                                format!(
                                    "field `i8` `getelementptr` `%{name}` without element pointer on i16 field slice `%{key}`"
                                ),
                            ));
                        };
                        if matches!(parent.kind, PtrKind::Base) {
                            return Err(r.unsupported(
                                ln,
                                format!(
                                    "field `i8` `getelementptr` `%{name}` directly on base pointer `%{b}` of i16 field slice `%{key}`"
                                ),
                            ));
                        }
                        let Ok(c) = k.parse::<u32>() else {
                            return Err(r.unsupported(
                                ln,
                                format!(
                                    "run-time `i8` `getelementptr` `%{name}` on i16 field slice `%{key}`"
                                ),
                            ));
                        };
                        let Some(new_off) = parent.byte_off.checked_add(c) else {
                            return Err(r.unsupported(
                                ln,
                                format!("offset overflow on field slice `%{key}`"),
                            ));
                        };
                        if !new_off.is_multiple_of(2) || new_off >= s {
                            return Err(r.unsupported(
                                ln,
                                format!(
                                    "misaligned or out-of-range field offset {new_off} in `getelementptr` `%{name}` on i16 field slice `%{key}`"
                                ),
                            ));
                        }
                        let (base_ref, delta) = match &parent.kind {
                            PtrKind::Elem { .. } => (b.to_string(), c / 2),
                            PtrKind::Field { base, elem_delta } if *elem_delta == 0 => {
                                (base.clone(), c / 2)
                            }
                            _ => (b.to_string(), c / 2),
                        };
                        derived.insert(
                            name.to_string(),
                            PtrInfo {
                                def_blk: bi,
                                byte_off: new_off,
                                iter: parent.iter.clone(),
                                kind: PtrKind::Field {
                                    base: base_ref,
                                    elem_delta: delta,
                                },
                            },
                        );
                    }
                    other => {
                        return Err(r.unsupported(
                            ln,
                            format!(
                                "unsupported `getelementptr` (`{other}`) on i16 field slice `%{key}`"
                            ),
                        ));
                    }
                }
            }
        }
        if derived.len() == before {
            break;
        }
    }

    let Some(stride) = stride else {
        return Err(r.unsupported(
            def_line,
            format!(
                "i16 field slice `%{key}` has no `[8 x i8]` or `[10 x i8]` element `getelementptr`"
            ),
        ));
    };
    let Some(bytes) = cap.checked_mul(stride) else {
        return Err(r.unsupported(
            def_line,
            format!("field-slice capacity {cap} * {stride} bytes for `%{key}` reaches 2^32"),
        ));
    };

    verify_i16(
        r,
        def_line,
        blocks,
        panic_set,
        &label_to_idx,
        &succs,
        icmps,
        raw_by_line,
        scope_lists,
        other_scopes,
        &derived,
        (key, l_off, len_ssa, len_blk, stride, mutable),
    )?;

    for (name, info) in derived {
        match info.kind {
            PtrKind::Base => {
                state.bases.insert(name, virt);
            }
            PtrKind::Elem { iter, fields } => {
                if mutable {
                    state.mut_ptrs.insert(name.clone());
                }
                state.elem_geps.insert(name, (virt, fields, iter));
            }
            PtrKind::Field { base, elem_delta } => {
                if mutable {
                    state.mut_ptrs.insert(name.clone());
                }
                state.field_geps.insert(name, (virt, base, elem_delta));
            }
        }
    }
    state.active = true;
    Ok(bytes)
}
