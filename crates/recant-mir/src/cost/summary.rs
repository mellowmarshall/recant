//! Unified directional bound (`DirBound`) and inductive loop-chain summary
//! (`LoopChain`, #476) for `worst_dir`, `blame::statements`, and `blame::over`.

use super::bound::{Delta, Rules, Shape, Side, dominates, equalities};
use super::chains::{Chains, untouched};
use super::graph::{Graph, ends};
use super::loop_runs::{Choice, Query};
use super::plan::{Loop, Node, Plan, Runs, Step};
use super::preserves::{Known, loop_links, propagate_level, writes_self};
use super::recur::{self, Chain};
use super::{CLASS_COUNT, Refused, Unbounded};
use crate::interp::Site;
use crate::ir::{Dir, Link, Proc};

#[derive(Clone, Copy, PartialEq, Eq)]
enum StopMode {
    FirstPassStops,
    SecondPassStops,
}

#[derive(Clone, Copy)]
enum Piece<'a> {
    Plan(&'a Plan, Runs<'a>),
    OneRound(&'a Loop),
}

struct Term<'a> {
    piece: Piece<'a>,
    times: u64,
}

/// Summary bound for a self-recursive procedure whose self call sits inside
/// a loop (`rec_in_loop.rc`, #476).
pub(crate) struct LoopChain {
    pub(crate) site: Site,
    base_plan: Plan,
    else_plan: Plan,
    v_lp: usize,
    call_marks: Vec<bool>,
    loop_mask: Vec<bool>,
    a_d: u64,
    p_max: u64,
    mode: StopMode,
}

/// Directional bound of a procedure in one direction.
pub(crate) type EmitSteps<'a> = &'a dyn Fn(&[Step]) -> Option<Vec<(Site, u64)>>;

pub(crate) enum DirBound {
    Plain(Plan),
    Chain { chains: Chains, calls: Vec<Site> },
    Summary(Box<LoopChain>),
}

impl LoopChain {
    fn new(
        p: &Proc,
        me: (usize, Dir),
        (writes, w_self): (&[Vec<bool>], &[Vec<bool>]),
        dir: Dir,
        chain: &Chain,
        ((gb, l_true), counter): ((usize, crate::ir::Label), usize),
    ) -> Option<LoopChain> {
        let [(b_call, j_call, call_dir)] = recur::self_calls(p, me.0)[..] else {
            return None;
        };
        if call_dir != me.1 || w_self.get(me.0)?.get(counter) != Some(&false) {
            return None;
        }
        let Link::Fork(gf) = ends(&p.blocks[gb], dir).1 else {
            return None;
        };
        let l_false = if gf.labels[0] == l_true {
            gf.labels[1]
        } else {
            gf.labels[0]
        };
        let base_plan = Plan::cut(p, dir, w_self, &[(gb, l_true)]).ok()?;
        let else_plan = Plan::cut(p, dir, w_self, &[(gb, l_false)]).ok()?;
        let else_top = else_plan.top.as_ref()?;
        let (v_lp, else_lp) = else_top
            .nodes
            .iter()
            .enumerate()
            .find_map(|(v, nd)| match nd {
                Node::Loop(lp) if lp.blocks.contains(&b_call) => Some((v, lp.as_ref())),
                _ => None,
            })?;
        let p_max = else_lp.min_n();
        if else_lp.unreached() || p_max == 0 {
            return None;
        }
        let v_call = else_lp
            .inside
            .nodes
            .iter()
            .position(|nd| matches!(nd, Node::Block(b) if *b == b_call))?;
        if !dominates(&else_lp.inside, v_call, &else_lp.backs)
            || !dominates(&else_lp.inside, v_call, &else_lp.exits)
        {
            return None;
        }
        let mut loop_mask = vec![false; p.blocks.len()];
        for &b in &else_lp.blocks {
            loop_mask[b] = true;
        }
        let mut else_g = Graph::new(p, dir);
        else_g.keep(gb, l_false);
        let entry = else_g.entry?;
        if !loop_mask[entry] {
            let mut seen = vec![false; p.blocks.len()];
            let mut stack = vec![entry];
            seen[entry] = true;
            while let Some(b) = stack.pop() {
                if matches!(ends(&p.blocks[b], dir).1, Link::Ends(_)) {
                    return None;
                }
                for e in &else_g.succ[b] {
                    if !loop_mask[e.to] && !seen[e.to] {
                        seen[e.to] = true;
                        stack.push(e.to);
                    }
                }
            }
        }
        let mut reachable = vec![false; p.blocks.len()];
        for nd in &else_top.nodes {
            for &b in super::plan::blocks(nd) {
                reachable[b] = true;
            }
        }
        let (members, entries, returns) = loop_links(&else_g, &reachable, else_lp);
        let shape = Shape {
            members: &members,
            top: else_lp.top,
            inside: &else_lp.inside,
            backs: &else_lp.backs,
            entries: &entries,
            returns: &returns,
        };
        let Link::Fork(f_top) = ends(&p.blocks[else_lp.top], dir).0 else {
            return None;
        };
        if entries.is_empty()
            || entries.iter().any(|l| *l != f_top.labels[0])
            || returns.iter().any(|l| *l != f_top.labels[1])
        {
            return None;
        }
        let rules = Rules::new(p, dir, w_self);
        let fixed = untouched(p, writes);
        let n_vars = p.blocks.first().map_or(0, |b| b.head.values().len());
        let mut found_mode: Option<StopMode> = None;
        for (k, side_top) in equalities(&f_top.cond, &f_top.values) {
            if k == counter || w_self[me.0].get(k) != Some(&false) || !rules.keeps(&shape, side_top)
            {
                continue;
            }
            if let Side::Var(u) = side_top
                && (u == counter || u == k || fixed.get(u) != Some(&true))
            {
                continue;
            }
            let Some((at_in_lp, step_k)) = rules.offsets(&shape, k) else {
                continue;
            };
            if step_k == 0 {
                continue;
            }
            let Some(o_in_lp) = at_in_lp[v_call] else {
                continue;
            };
            let Delta::Off(d_before) =
                recur::before(&p.blocks[b_call], n_vars, w_self, j_call, dir, k)
            else {
                continue;
            };
            let off_call = o_in_lp.wrapping_add(d_before);
            let (ins, _) = propagate_level(p, dir, w_self, &fixed, &else_g, else_top, k);
            let pre = ins[v_lp];
            let k_top_1 = match (pre, side_top) {
                (Known::Rel { var: None, off: po }, Side::Lit(_))
                    if off_call.wrapping_add(po) != 0 =>
                {
                    found_mode = Some(StopMode::FirstPassStops);
                    break;
                }
                (Known::Rel { var: None, off: po }, Side::Lit(l_k))
                    if off_call.wrapping_add(po) == 0 =>
                {
                    Some(l_k)
                }
                (
                    Known::Rel {
                        var: Some((u, true)),
                        off: po,
                    },
                    Side::Var(v),
                ) if u == v => Some(0u32.wrapping_sub(off_call).wrapping_sub(po)),
                _ => None,
            };
            let Some(k1) = k_top_1 else { continue };
            let mut exits_blocked = !else_lp.exits.is_empty();
            for &u_blk in &else_lp.blocks {
                for e in &else_g.succ[u_blk] {
                    if members[e.to] {
                        continue;
                    }
                    let Some(v_u) = else_lp
                        .inside
                        .nodes
                        .iter()
                        .position(|nd| matches!(nd, Node::Block(b) if *b == u_blk))
                    else {
                        exits_blocked = false;
                        break;
                    };
                    let (Some(o_u), Delta::Off(d_u), Link::Fork(f_out)) = (
                        at_in_lp[v_u],
                        rules.block_delta(u_blk, k),
                        ends(&p.blocks[u_blk], dir).1,
                    ) else {
                        exits_blocked = false;
                        break;
                    };
                    let ok_edge = e.label == f_out.labels[0]
                        && equalities(&f_out.cond, &f_out.values).into_iter().any(
                            |(ck, s)| match (ck == k, s) {
                                (true, Side::Lit(l_ex)) => {
                                    k1.wrapping_add(o_u).wrapping_add(d_u) != l_ex
                                }
                                _ => false,
                            },
                        );
                    if !ok_edge {
                        exits_blocked = false;
                        break;
                    }
                }
            }
            if exits_blocked {
                found_mode = Some(StopMode::SecondPassStops);
                break;
            }
        }
        let mode = found_mode?;
        let mut call_marks = vec![false; p.blocks.len()];
        call_marks[b_call] = true;
        Some(LoopChain {
            site: chain.site,
            base_plan,
            else_plan,
            v_lp,
            call_marks,
            loop_mask,
            a_d: chain.activations,
            p_max,
            mode,
        })
    }

    fn else_loop(&self) -> &Loop {
        let top = self.else_plan.top.as_ref().expect("else_plan has top");
        match &top.nodes[self.v_lp] {
            Node::Loop(lp) => lp,
            Node::Block(_) => unreachable!(),
        }
    }

    fn candidates(&self) -> Vec<Vec<Term<'_>>> {
        let cm = &self.call_marks[..];
        let lm = &self.loop_mask[..];
        let mut out = vec![
            vec![
                Term {
                    piece: Piece::Plan(&self.else_plan, Runs::All),
                    times: 1,
                },
                Term {
                    piece: Piece::Plan(&self.base_plan, Runs::All),
                    times: self.p_max,
                },
            ],
            vec![
                Term {
                    piece: Piece::Plan(&self.else_plan, Runs::To(cm)),
                    times: 1,
                },
                Term {
                    piece: Piece::Plan(&self.else_plan, Runs::Avoiding(lm)),
                    times: 1,
                },
            ],
        ];
        if self.mode == StopMode::SecondPassStops {
            out.push(vec![
                Term {
                    piece: Piece::Plan(&self.else_plan, Runs::To(cm)),
                    times: self.a_d.saturating_sub(2),
                },
                Term {
                    piece: Piece::Plan(&self.base_plan, Runs::All),
                    times: self.p_max,
                },
                Term {
                    piece: Piece::Plan(&self.else_plan, Runs::All),
                    times: 1,
                },
                Term {
                    piece: Piece::OneRound(self.else_loop()),
                    times: 1,
                },
                Term {
                    piece: Piece::Plan(&self.else_plan, Runs::Avoiding(lm)),
                    times: 1,
                },
            ]);
        }
        out
    }

    fn term_cost<const N: usize>(t: &Term<'_>, own: &[[u64; N]], k: usize) -> u64 {
        let single = match t.piece {
            Piece::Plan(pl, r) => pl.figure(own, r)[k],
            Piece::OneRound(lp) => lp.choice_cost(own, k, Choice::Query(Query::OneRound), &[]),
        };
        single.saturating_mul(t.times)
    }

    fn best_terms<const N: usize>(&self, own: &[[u64; N]], k: usize) -> (u64, Vec<Term<'_>>) {
        let cands = self.candidates();
        let eval = |ts: &[Term<'_>]| {
            ts.iter()
                .fold(0u64, |a, t| a.saturating_add(Self::term_cost(t, own, k)))
        };
        let best = cands
            .into_iter()
            .max_by_key(|ts| eval(ts))
            .unwrap_or_default();
        (eval(&best), best)
    }
}

impl DirBound {
    /// Analyze `p` in direction `dir`.
    pub(crate) fn new(
        p: &Proc,
        me: Option<(usize, Dir)>,
        writes: &[Vec<bool>],
        dir: Dir,
    ) -> Result<DirBound, Unbounded> {
        let w_self = match me {
            Some(me) => writes_self(p, me, writes),
            None => Vec::new(),
        };
        let w_plan = if w_self.is_empty() { writes } else { &w_self };
        let chain = match me {
            Some(me) => recur::chain(p, me, w_plan, dir)?,
            None => None,
        };
        let plan = Plan::new(p, dir, w_plan)?;
        let Some((c, me)) = chain.zip(me) else {
            return Ok(DirBound::Plain(plan));
        };
        let calls = recur::calls_by_block(p, me.0);
        if plan.worst(&calls)[0] > 1 {
            if let Some(lc) = c
                .guards
                .iter()
                .find_map(|&gc| LoopChain::new(p, me, (writes, w_plan), dir, &c, gc))
            {
                return Ok(DirBound::Summary(Box::new(lc)));
            }
            return Err(Unbounded::SelfCall {
                site: c.site,
                dir,
                why: Refused::Tree,
                other: false,
            });
        }
        let call_sites = recur::self_calls(p, me.0)
            .into_iter()
            .map(|s| Site::Instr(s.0, s.1))
            .collect();
        let chains = Chains::new(p, me.0, writes, w_plan, dir, &c, plan);
        Ok(DirBound::Chain {
            chains,
            calls: call_sites,
        })
    }

    pub(crate) fn is_recursive(&self) -> bool {
        match self {
            DirBound::Plain(_) => false,
            DirBound::Chain { chains, .. } => chains.activations > 1,
            DirBound::Summary(_) => true,
        }
    }

    pub(crate) fn site(&self) -> Option<Site> {
        match self {
            DirBound::Plain(pl) => pl.site(),
            DirBound::Chain { calls, .. } => calls.first().copied(),
            DirBound::Summary(lc) => Some(lc.site),
        }
    }

    pub(crate) fn worst<const N: usize>(&self, own: &[[u64; N]]) -> [u64; N] {
        match self {
            DirBound::Plain(pl) => pl.worst(own),
            DirBound::Chain { chains, .. } => {
                let runs = chains.worst(own);
                std::array::from_fn(|k| runs[k].events)
            }
            DirBound::Summary(lc) => std::array::from_fn(|k| lc.best_terms(own, k).0),
        }
    }

    pub(crate) fn passes<const N: usize>(&self, own: &[[u64; N]], k: usize, out: &mut [u64]) {
        match self {
            DirBound::Plain(pl) => pl.passes(own, k, Runs::All, 1, out),
            DirBound::Chain { chains, .. } => {
                let run = chains.worst(own)[k];
                run.outer.0.passes(own, k, run.outer.1, run.calling, out);
                run.last.0.passes(own, k, run.last.1, 1, out);
            }
            DirBound::Summary(lc) => {
                for t in lc.best_terms(own, k).1 {
                    match t.piece {
                        Piece::Plan(pl, r) => pl.passes(own, k, r, t.times, out),
                        Piece::OneRound(lp) => lp.choice_passes(
                            own,
                            k,
                            Choice::Query(Query::OneRound),
                            &[],
                            t.times,
                            out,
                        ),
                    }
                }
            }
        }
    }

    pub(crate) fn steps_for_over(
        &self,
        own: &[[u64; CLASS_COUNT]],
        k: usize,
        emit_steps: EmitSteps<'_>,
    ) -> Option<Vec<(Site, u64)>> {
        match self {
            DirBound::Plain(pl) => emit_steps(&pl.heaviest(own, k)),
            DirBound::Chain { chains, calls } => {
                let run = chains.worst(own)[k];
                let last = emit_steps(&run.last.0.steps(own, k, run.last.1))?;
                if run.calling == 0 {
                    return Some(last);
                }
                let outer = emit_steps(&run.outer.0.steps(own, k, run.outer.1))?;
                let at = outer.iter().position(|x| calls.contains(&x.0));
                let at = at.map_or(outer.len(), |i| i + 1);
                let times = |x: &(Site, u64)| (x.0, x.1.saturating_mul(run.calling));
                let (to, back) = outer.split_at(at);
                Some(
                    to.iter()
                        .map(times)
                        .chain(last)
                        .chain(back.iter().map(times))
                        .collect(),
                )
            }
            DirBound::Summary(lc) => {
                let mut out = Vec::new();
                for t in lc.best_terms(own, k).1 {
                    if t.times == 0 {
                        continue;
                    }
                    let seq = match t.piece {
                        Piece::Plan(pl, r) => emit_steps(&pl.steps(own, k, r))?,
                        Piece::OneRound(lp) => {
                            let ev = lp.choice_cost(own, k, Choice::Query(Query::OneRound), &[]);
                            vec![(lp.site, ev)]
                        }
                    };
                    out.extend(seq.into_iter().map(|(s, e)| (s, e.saturating_mul(t.times))));
                }
                Some(out)
            }
        }
    }
}
