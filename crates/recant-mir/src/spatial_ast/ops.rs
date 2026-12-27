use super::{
    Declarations, LoweredSpatialProgram, Site, SpatialAstError as Error, Transfer, arithmetic,
};
use crate::spatial::{
    ChannelId,
    ChannelOp::{self, *},
    RegionSpec,
};
use recant_ast::ast::{ExprKind, Name, Program, Stmt, StmtKind, UpdateOp};
use recant_ast::span::Span;
use std::collections::{BTreeMap, BTreeSet};

/// Bound both empty call trees and the expanded Kahn graph. Visit the AST
/// with an explicit stack so deep call chains do not exhaust the host stack.
const MAX_STEPS: usize = 1 << 20;

pub(super) fn traces(
    out: &mut LoweredSpatialProgram,
    ast: &Program,
    declarations: &Declarations<'_>,
    sites: BTreeMap<Span, (ChannelId, &Site<'_>)>,
) -> Result<(), Error> {
    let procedures: BTreeMap<_, _> = ast
        .procs
        .iter()
        .map(|p| (p.name.text.as_str(), p.body.as_slice()))
        .collect();
    let temporaries: BTreeMap<_, _> = ast.vars[out.temporaries.clone()]
        .iter()
        .map(|x| (x.span, &x.text))
        .collect();
    let mut active = BTreeSet::new();
    let mut stack = vec![("main", None, procedures["main"])];
    let mut occupancy = vec![0usize; declarations.channels.len()];
    let mut budget = MAX_STEPS;
    while let Some((name, owner, body)) = stack.pop() {
        let Some(first) = body.first() else {
            active.remove(name);
            continue;
        };
        let span = first.span;
        let len = body.iter().take_while(|s| s.span == span).count();
        let (group, rest) = body.split_at(len);
        stack.push((name, owner, rest));
        budget = budget.checked_sub(len).ok_or(Error::ExpansionLimit)?;
        let site = sites.get(&span);
        if site.is_none() && len == 1 && matches!(first.kind, StmtKind::Skip) {
            continue;
        }
        if site.is_none()
            && len == 1
            && let StmtKind::Call(callee) = &first.kind
        {
            let called = callee.text.as_str();
            let (region, _) = called.split_once("::").ok_or(Error::Unsupported(span))?;
            let id = out
                .region_names
                .get(region)
                .ok_or_else(|| Error::UnknownRegion(region.into()))?;
            let rank = id.0 as usize;
            if owner.is_some_and(|current| current != rank) {
                return Err(Error::Unsupported(span));
            }
            if owner.is_none() {
                out.call_order.push(called.into());
            }
            if !active.insert(called) {
                return Err(Error::ExpansionLimit);
            }
            stack.push((called, Some(rank), procedures[called]));
            continue;
        }
        let rank = owner.ok_or(Error::Unsupported(span))?;
        if let Some(&(id, site)) = site {
            let op = transfer(
                out,
                rank,
                name,
                group,
                id,
                site,
                temporaries.get(&span).copied(),
            )?;
            let ring = out.channel_layout.get_mut(&id).ok_or(Error::InvalidStore)?;
            let count = &mut occupancy[id.0 as usize];
            if matches!(op, Send { .. }) {
                *count += 1;
                if *count > ring.buffer.len() {
                    return Err(Error::Schedule(id));
                }
                ring.peak = ring.peak.max(*count);
                ring.words += 1;
            } else {
                *count = count.checked_sub(1).ok_or(Error::Schedule(id))?;
            }
            if matches!(op, Commit { .. }) {
                out.program.regions[rank].allows_horizon = true;
                out.commit_order.push(id);
            }
            out.program.regions[rank].ops.push(op);
        } else {
            let region = &mut out.program.topology.regions[rank];
            let ops = &mut out.program.regions[rank].ops;
            let start = ops.len();
            let [stmt] = group else {
                return Err(Error::Unsupported(span));
            };
            local(
                region,
                declarations.regions[rank].state.len(),
                ops,
                stmt,
                |x| {
                    let (r, var) = x.text.split_once("::").ok_or(Error::Unsupported(x.span))?;
                    out.state_layout
                        .get(&(r.into(), var.into()))
                        .filter(|slot| slot.region.0 as usize == rank)
                        .map(|slot| slot.reg)
                        .ok_or(Error::Unsupported(x.span))
                },
            )?;
            budget = budget
                .checked_sub(ops.len() - start)
                .ok_or(Error::ExpansionLimit)?;
        }
    }
    Ok(())
}

/// A single checked source site can span many array guards, exchanges and
/// cursor updates. Use its original operation and owned place exactly once.
/// Cross-check the exchange, direction and output horizon against the AST.
fn transfer(
    out: &LoweredSpatialProgram,
    rank: usize,
    name: &str,
    group: &[Stmt],
    channel: ChannelId,
    site: &Site<'_>,
    temporary: Option<&String>,
) -> Result<ChannelOp, Error> {
    let owner = &out.program.topology.regions[rank].name;
    let stream = &out.program.topology.channels[channel.0 as usize];
    let mismatch = || Error::Layout(stream.name.clone());
    if name != format!("{owner}::{}", site.procedure) {
        return Err(mismatch());
    }
    let exchange = super::transfer::word(
        group,
        site.transfer,
        stream,
        &out.channel_layout[&channel],
        out.temporaries.end,
    )
    .ok_or_else(mismatch)?;
    match (site.transfer, site.place) {
        (Transfer::Commit, None) if temporary == Some(exchange) => Ok(Commit { channel }),
        (op @ (Transfer::Send | Transfer::Recv), Some(place)) => {
            let bare = place
                .strip_prefix(owner.as_str())
                .and_then(|rest| rest.strip_prefix("::"))
                .unwrap_or(place);
            if *exchange != format!("{owner}::{bare}") {
                return Err(mismatch());
            }
            let reg = out
                .state_layout
                .get(&(owner.clone(), bare.into()))
                .ok_or_else(mismatch)?
                .reg;
            Ok(if op == Transfer::Send {
                Send { channel, reg }
            } else {
                Recv { channel, reg }
            })
        }
        _ => Err(mismatch()),
    }
}

fn local(
    region: &mut RegionSpec,
    scratch: usize,
    ops: &mut Vec<ChannelOp>,
    stmt: &Stmt,
    register: impl Fn(&Name) -> Result<usize, Error>,
) -> Result<(), Error> {
    match &stmt.kind {
        StmtKind::Swap(a, b) => ops.push(SwapReg {
            a: register(a)?,
            b: register(b)?,
        }),
        StmtKind::Update { op, x, e } => {
            let reg = register(x)?;
            match (op, &e.kind) {
                (UpdateOp::Add | UpdateOp::Sub, ExprKind::Lit(n)) => {
                    let imm = if *op == UpdateOp::Add {
                        *n
                    } else {
                        n.wrapping_neg()
                    };
                    ops.push(AddImm { reg, imm });
                }
                (UpdateOp::Rotl | UpdateOp::Rotr, ExprKind::Lit(n)) => {
                    let bits = if *op == UpdateOp::Rotl {
                        *n
                    } else {
                        n.wrapping_neg()
                    };
                    ops.push(RotlImm { reg, bits });
                }
                (UpdateOp::Xor, ExprKind::Var(y)) => ops.push(XorReg {
                    dst: reg,
                    src: register(y)?,
                }),
                (UpdateOp::Xor, ExprKind::Lit(n)) => {
                    region.local_words = region.local_words.max(scratch + 1);
                    ops.extend([
                        AddImm {
                            reg: scratch,
                            imm: *n,
                        },
                        XorReg {
                            dst: reg,
                            src: scratch,
                        },
                        AddImm {
                            reg: scratch,
                            imm: n.wrapping_neg(),
                        },
                    ]);
                }
                (UpdateOp::Add | UpdateOp::Sub, ExprKind::Var(y)) => {
                    region.local_words = region.local_words.max(scratch + 3);
                    arithmetic::accumulate(ops, reg, register(y)?, scratch, *op == UpdateOp::Sub)?;
                }
                _ => return Err(Error::Unsupported(e.span)),
            }
        }
        _ => return Err(Error::Unsupported(stmt.span)),
    }
    Ok(())
}
