#![doc = "Internal dual-rail cell evaluation and bidirectional constraint propagation rules."]

use crate::adiabatic::{AdiabaticCell, AdiabaticCellKind, AdiabaticError, WireId};
use crate::adiabatic_sim::DualRailVal;

pub(crate) fn eval_cell_dual_rail(
    cell: &AdiabaticCell,
    ins: &[DualRailVal],
) -> Result<[DualRailVal; 3], AdiabaticError> {
    let mut out = [DualRailVal::from_bool(false); 3];
    match cell.kind {
        AdiabaticCellKind::Buffer => {
            out[0] = DualRailVal {
                q: ins[0].q,
                qb: ins[0].qb,
            };
        }
        AdiabaticCellKind::Inv => {
            out[0] = DualRailVal {
                q: ins[0].qb,
                qb: ins[0].q,
            };
        }
        AdiabaticCellKind::AndOr => {
            out[0] = DualRailVal {
                q: ins[0].q && ins[1].q,
                qb: ins[0].qb || ins[1].qb,
            };
        }
        AdiabaticCellKind::NandNor => {
            out[0] = DualRailVal {
                q: ins[0].qb || ins[1].qb,
                qb: ins[0].q && ins[1].q,
            };
        }
        AdiabaticCellKind::XorXnor => {
            out[0] = DualRailVal {
                q: (ins[0].q && ins[1].qb) || (ins[0].qb && ins[1].q),
                qb: (ins[0].q && ins[1].q) || (ins[0].qb && ins[1].qb),
            };
        }
        AdiabaticCellKind::Mux2 => {
            let (s, x, y) = (ins[0], ins[1], ins[2]);
            out[0] = DualRailVal {
                q: (s.q && x.q) || (s.qb && y.q),
                qb: (s.q && x.qb) || (s.qb && y.qb),
            };
        }
        AdiabaticCellKind::Fredkin => {
            let (c, a, b) = (ins[0], ins[1], ins[2]);
            out[0] = DualRailVal { q: c.q, qb: c.qb };
            out[1] = DualRailVal {
                q: (c.q && b.q) || (c.qb && a.q),
                qb: (c.q && b.qb) || (c.qb && a.qb),
            };
            out[2] = DualRailVal {
                q: (c.q && a.q) || (c.qb && b.q),
                qb: (c.q && a.qb) || (c.qb && b.qb),
            };
        }
    }
    for (idx, &out_w) in cell.outputs.iter().enumerate() {
        if !out[idx].is_valid() {
            return Err(AdiabaticError::DualRailViolation {
                wire: out_w,
                q: out[idx].q,
                qb: out[idx].qb,
            });
        }
    }
    Ok(out)
}

pub(crate) fn assign_val(
    vals: &mut [Option<DualRailVal>],
    wire: WireId,
    val: DualRailVal,
) -> Result<bool, AdiabaticError> {
    if !val.is_valid() {
        return Err(AdiabaticError::DualRailViolation {
            wire,
            q: val.q,
            qb: val.qb,
        });
    }
    let wire_count = vals.len();
    let slot = vals
        .get_mut(wire.0)
        .ok_or(AdiabaticError::WireOutOfRange { wire, wire_count })?;
    match *slot {
        Some(prev) if prev == val => Ok(false),
        Some(_) => Err(AdiabaticError::BackwardContradiction { wire }),
        None => {
            *slot = Some(val);
            Ok(true)
        }
    }
}

fn read_val(
    vals: &[Option<DualRailVal>],
    wire: WireId,
) -> Result<Option<DualRailVal>, AdiabaticError> {
    vals.get(wire.0)
        .copied()
        .ok_or(AdiabaticError::WireOutOfRange {
            wire,
            wire_count: vals.len(),
        })
}

fn link_equal(
    vals: &mut [Option<DualRailVal>],
    a: WireId,
    b: WireId,
) -> Result<bool, AdiabaticError> {
    let mut changed = false;
    if let Some(va) = read_val(vals, a)? {
        changed |= assign_val(vals, b, va)?;
    }
    if let Some(vb) = read_val(vals, b)? {
        changed |= assign_val(vals, a, vb)?;
    }
    Ok(changed)
}

pub(crate) fn propagate_cell(
    vals: &mut [Option<DualRailVal>],
    cell: &AdiabaticCell,
) -> Result<bool, AdiabaticError> {
    let mut changed = false;
    match cell.kind {
        AdiabaticCellKind::Buffer => {
            changed |= link_equal(vals, cell.inputs[0], cell.outputs[0])?;
        }
        AdiabaticCellKind::Inv => {
            let (a, q) = (cell.inputs[0], cell.outputs[0]);
            if let Some(va) = read_val(vals, a)? {
                changed |= assign_val(vals, q, DualRailVal { q: va.qb, qb: va.q })?;
            }
            if let Some(vq) = read_val(vals, q)? {
                changed |= assign_val(vals, a, DualRailVal { q: vq.qb, qb: vq.q })?;
            }
        }
        AdiabaticCellKind::XorXnor => {
            let (a, b, q) = (cell.inputs[0], cell.inputs[1], cell.outputs[0]);
            let xor = |x: DualRailVal, y: DualRailVal| DualRailVal {
                q: (x.q && y.qb) || (x.qb && y.q),
                qb: (x.q && y.q) || (x.qb && y.qb),
            };
            if let (Some(va), Some(vb)) = (read_val(vals, a)?, read_val(vals, b)?) {
                changed |= assign_val(vals, q, xor(va, vb))?;
            }
            if let (Some(va), Some(vq)) = (read_val(vals, a)?, read_val(vals, q)?) {
                changed |= assign_val(vals, b, xor(va, vq))?;
            }
            if let (Some(vb), Some(vq)) = (read_val(vals, b)?, read_val(vals, q)?) {
                changed |= assign_val(vals, a, xor(vb, vq))?;
            }
        }
        AdiabaticCellKind::AndOr => {
            let (a, b, q) = (cell.inputs[0], cell.inputs[1], cell.outputs[0]);
            let (va, vb, vq) = (read_val(vals, a)?, read_val(vals, b)?, read_val(vals, q)?);
            if let (Some(x), Some(y)) = (va, vb) {
                changed |= assign_val(
                    vals,
                    q,
                    DualRailVal {
                        q: x.q && y.q,
                        qb: x.qb || y.qb,
                    },
                )?;
            } else if va.is_some_and(|x| !x.q) || vb.is_some_and(|y| !y.q) {
                changed |= assign_val(vals, q, DualRailVal::from_bool(false))?;
            }
            if let Some(o) = vq {
                if o.q {
                    changed |= assign_val(vals, a, DualRailVal::from_bool(true))?;
                    changed |= assign_val(vals, b, DualRailVal::from_bool(true))?;
                } else {
                    if va.is_some_and(|x| x.q) {
                        changed |= assign_val(vals, b, DualRailVal::from_bool(false))?;
                    }
                    if vb.is_some_and(|y| y.q) {
                        changed |= assign_val(vals, a, DualRailVal::from_bool(false))?;
                    }
                }
            }
        }
        AdiabaticCellKind::NandNor => {
            let (a, b, q) = (cell.inputs[0], cell.inputs[1], cell.outputs[0]);
            let (va, vb, vq) = (read_val(vals, a)?, read_val(vals, b)?, read_val(vals, q)?);
            if let (Some(x), Some(y)) = (va, vb) {
                changed |= assign_val(
                    vals,
                    q,
                    DualRailVal {
                        q: x.qb || y.qb,
                        qb: x.q && y.q,
                    },
                )?;
            } else if va.is_some_and(|x| !x.q) || vb.is_some_and(|y| !y.q) {
                changed |= assign_val(vals, q, DualRailVal::from_bool(true))?;
            }
            if let Some(o) = vq {
                if !o.q {
                    changed |= assign_val(vals, a, DualRailVal::from_bool(true))?;
                    changed |= assign_val(vals, b, DualRailVal::from_bool(true))?;
                } else {
                    if va.is_some_and(|x| x.q) {
                        changed |= assign_val(vals, b, DualRailVal::from_bool(false))?;
                    }
                    if vb.is_some_and(|y| y.q) {
                        changed |= assign_val(vals, a, DualRailVal::from_bool(false))?;
                    }
                }
            }
        }
        AdiabaticCellKind::Mux2 => {
            let (s, x, y, q) = (
                cell.inputs[0],
                cell.inputs[1],
                cell.inputs[2],
                cell.outputs[0],
            );
            let (vs, vx, vy) = (read_val(vals, s)?, read_val(vals, x)?, read_val(vals, y)?);
            if let (Some(s_v), Some(x_v), Some(y_v)) = (vs, vx, vy) {
                changed |= assign_val(
                    vals,
                    q,
                    DualRailVal {
                        q: (s_v.q && x_v.q) || (s_v.qb && y_v.q),
                        qb: (s_v.q && x_v.qb) || (s_v.qb && y_v.qb),
                    },
                )?;
            }
            if let Some(s_v) = read_val(vals, s)? {
                changed |= if s_v.q {
                    link_equal(vals, x, q)?
                } else {
                    link_equal(vals, y, q)?
                };
            }
            if let (Some(x_v), Some(y_v)) = (read_val(vals, x)?, read_val(vals, y)?) {
                if x_v == y_v {
                    changed |= assign_val(vals, q, x_v)?;
                } else if let Some(q_v) = read_val(vals, q)? {
                    if q_v == x_v {
                        changed |= assign_val(vals, s, DualRailVal::from_bool(true))?;
                    } else if q_v == y_v {
                        changed |= assign_val(vals, s, DualRailVal::from_bool(false))?;
                    }
                }
            }
        }
        AdiabaticCellKind::Fredkin => {
            let (c, a, b) = (cell.inputs[0], cell.inputs[1], cell.inputs[2]);
            let (co, ao, bo) = (cell.outputs[0], cell.outputs[1], cell.outputs[2]);
            changed |= link_equal(vals, c, co)?;
            if let Some(vc) = read_val(vals, c)? {
                if vc.q {
                    changed |= link_equal(vals, a, bo)?;
                    changed |= link_equal(vals, b, ao)?;
                } else {
                    changed |= link_equal(vals, a, ao)?;
                    changed |= link_equal(vals, b, bo)?;
                }
            }
        }
    }
    Ok(changed)
}
