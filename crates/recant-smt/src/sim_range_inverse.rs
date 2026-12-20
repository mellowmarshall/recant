use super::{expr_fact, fact};
use crate::backend_cert::BackendError;
use crate::rmir_word::{Words, truth, update};
use crate::sim_relation::Code;
use crate::smtlib::{Script, Sort, and, app, lit, not};
use recant_backend::{
    Compiled,
    ranges::{self, Fact},
};
use recant_mir::ir::{Instr, Link, Value};
use std::collections::HashMap;

#[path = "sim_range_literal.rs"]
mod literal;

fn on_edge(link: &Link, label: usize, words: &Words<'_>) -> Result<String, BackendError> {
    if let Link::Fork(f) = link {
        let cond = truth(&words.expr(&f.cond).map_err(BackendError::Rmir)?);
        return Ok(if label == 0 { cond } else { not(&cond) });
    }
    Ok("true".into())
}

pub(crate) fn claims(
    s: &mut Script,
    claims: &mut Vec<String>,
    code: &Code,
    compiled: &Compiled,
) -> Result<(), BackendError> {
    let (facts, sites) = compiled.ranged(code.target);
    let msize = compiled.layout.msize();
    let has_offset = facts
        .iter()
        .flatten()
        .any(|f| matches!(f, Fact::OffsetBelow(..)));
    let has_expr = !compiled.ranged_expr(code.target).is_empty();
    if sites.is_empty()
        || !compiled.bits.is_empty()
        || (!has_offset && !has_expr && literal::protects(&code.proc, sites, msize))
    {
        return Ok(());
    }
    let inverse = recant_mir::invert::proc(&code.proc);
    let ((inv_facts, _), inv_expr_facts) = ranges::asserted_full(&inverse, msize);
    let flags = HashMap::new();
    for (k, b) in inverse.blocks.iter().enumerate() {
        let fwd = inverse.blocks.len() - 1 - k;
        if code.threaded.contains(&fwd) {
            continue;
        }
        let tag = format!("rev_range_{}_{}", code.target.prefix(), k);
        let free = |s: &mut Script, v: Value| s.declare(&format!("{tag}_{}", v.0), Sort::Bv(32));
        let mut env: HashMap<_, _> = b.head.values().iter().map(|v| (v, free(s, v))).collect();
        let entry: Vec<_> = b.head.values().iter().map(|v| env[&v].clone()).collect();
        let block_facts = |j: usize, ws: &[String]| {
            let mut fs: Vec<String> = inv_facts[j].iter().filter_map(|f| fact(f, ws)).collect();
            fs.extend(
                inv_expr_facts
                    .get(j)
                    .into_iter()
                    .flatten()
                    .filter_map(|ef| expr_fact(ef, ws)),
            );
            and(&fs)
        };
        let pre = block_facts(k, &entry);
        if matches!(b.head, Link::Ends(_)) {
            claims.push(pre.clone());
        }
        for (j, i) in b.body.iter().enumerate() {
            let words = Words {
                proc: &inverse.name,
                env: &env,
                flags: &flags,
            };
            if let Instr::Mem { addr, .. } = i
                && sites.binary_search(&(fwd, b.body.len() - 1 - j)).is_ok()
            {
                let addr = words.expr(addr).map_err(BackendError::Rmir)?;
                claims.push(app(
                    "=>",
                    &[&pre, &app("bvult", &[&addr, &lit(32, u64::from(msize))])],
                ));
            }
            match i {
                Instr::Update { op, dst, src, e } => {
                    let rhs = words.expr(e).map_err(BackendError::Rmir)?;
                    let v = update(*op, &env[src], &rhs);
                    env.insert(*dst, s.define("rr", Sort::Bv(32), &v));
                }
                Instr::Swap { dst, src } => {
                    let (a, b) = (env[&src.0].clone(), env[&src.1].clone());
                    env.insert(dst.0, b);
                    env.insert(dst.1, a);
                }
                Instr::Mem { dst, .. } | Instr::Flag { dst, .. } => {
                    env.insert(*dst, free(s, *dst));
                }
                Instr::Call { results, .. } => {
                    for v in results {
                        env.insert(v, free(s, v));
                    }
                }
            }
        }
        let tail = Words {
            proc: &inverse.name,
            env: &env,
            flags: &flags,
        };
        let passed: Vec<_> = b.tail.values().iter().map(|v| env[&v].clone()).collect();
        for (ti, label) in b.tail.labels().iter().enumerate() {
            let Some((j, hi)) = inverse.blocks.iter().enumerate().find_map(|(j, blk)| {
                blk.head
                    .labels()
                    .iter()
                    .position(|l| l == label)
                    .map(|hi| (j, hi))
            }) else {
                return Err(BackendError::Mismatch(format!(
                    "missing inverse label {label:?}"
                )));
            };
            if inv_facts[j].is_empty() && inv_expr_facts.get(j).is_none_or(Vec::is_empty) {
                continue;
            }
            let h = &inverse.blocks[j].head;
            let head_env = h.values().iter().zip(passed.iter().cloned()).collect();
            let head = Words {
                proc: &inverse.name,
                env: &head_env,
                flags: &flags,
            };
            let guard = and(&[
                pre.clone(),
                on_edge(&b.tail, ti, &tail)?,
                on_edge(h, hi, &head)?,
            ]);
            claims.push(app("=>", &[&guard, &block_facts(j, &passed)]));
        }
    }
    Ok(())
}
