//! Check operations at their original widths before lowering a counted
//! loop to words. The trip proof supplies the unroll count directly.
//! Each copy then uses the existing reversible shadow and history rules.

use crate::bound_facts::parse_ranges;
use crate::index_loop::{Interval, Values};
use crate::llvm::{Function, Op, Operand, Pred};
use crate::store_loop_index::access;
use crate::trips_i64::count;
use crate::unroll;
use crate::{Error, Unrolled};

fn check(f: &Function, head: &str, lines: &[(usize, String)]) -> Result<Unrolled, (usize, String)> {
    let loops = unroll::loops(f).map_err(|e| (f.line, e.to_string()))?;
    let [lp] = loops.as_slice() else {
        return Err((f.line, "expected one counted i64 loop".into()));
    };
    let ranges = parse_ranges(head);
    let mut v = Values::new(f, &ranges, lines).map_err(|e| (f.line, e))?;
    let c = count(f, lp, &mut v).map_err(|e| (f.blocks[lp.header].term_line, e))?;
    for (bi, b) in f.blocks.iter().enumerate() {
        let active = lp.blocks.contains(&bi) && v.facts.dom[bi][c.body];
        let hi = if active { c.active.hi } else { c.last };
        v.counter = Some((c.phi, Interval { hi, ..c.active }));
        for p in &b.phis {
            if p.width == 64 && p.name != c.phi {
                return Err((p.line, format!("unproven i64 phi `%{}`", p.name)));
            }
        }
        for i in &b.insts {
            access(f, i, &v, &c, active).map_err(|e| (i.line, e))?;
            if matches!(i.op, Op::Load(..) | Op::Store(..)) {
                continue;
            }
            let ok = if i.width == 64 || (i.arg_width == 64 && matches!(i.op, Op::Trunc(_))) {
                v.range(&Operand::Local(i.name.clone())).is_some()
            } else if i.arg_width == 64 {
                matches!(&i.op, Op::Icmp(_,a,b) if v.range(a).is_some() && v.range(b).is_some())
            } else {
                true
            };
            if !ok {
                return Err((
                    i.line,
                    format!("i64 index `%{}` lacks a non-wrapping word bound", i.name),
                ));
            }
        }
    }
    Ok(Unrolled {
        block: f.blocks[lp.header].label.clone(),
        times: c.times,
        steps: None,
    })
}

pub(crate) fn prove(
    f: &mut Function,
    head: &str,
    lines: &[(usize, String)],
) -> Result<Vec<Unrolled>, Error> {
    let plan = check(f, head, lines).map_err(|(line, construct)| Error::Unsupported {
        func: f.name.clone(),
        line,
        construct,
    })?;
    for (_, w) in &mut f.params {
        *w = (*w).min(32);
    }
    for b in &mut f.blocks {
        for p in &mut b.phis {
            p.width = p.width.min(32);
        }
        for i in &mut b.insts {
            if i.arg_width == 64
                && let Op::Icmp(pred, ..) = &mut i.op
            {
                *pred = match *pred {
                    Pred::Slt => Pred::Ult,
                    Pred::Sle => Pred::Ule,
                    Pred::Sgt => Pred::Ugt,
                    Pred::Sge => Pred::Uge,
                    other => other,
                };
            }
            i.width = i.width.min(32);
            i.arg_width = i.arg_width.min(32);
        }
    }
    Ok(vec![plan])
}
