//! Static unsigned upper-bound analysis for local-array indices (#462).
//!
//! Computes sound non-negative upper bounds (`0 <= v <= M`) per basic block
//! by combining parameter `range(iW lo, hi)` attributes, value definitions
//! ([`crate::local_bounds_eval`]), dominating branch guards, and bounded
//! counted loop counters.

use crate::local_bounds_cmp::{IcmpInfo, Pred, apply_cmp_fact};
use crate::local_bounds_eval::{
    eval_def, is_nonneg, is_nonzero, max_of, parse_add_step, parse_icmp, parse_param_ranges,
    parse_phi_edges, parse_signed_const, sign_bit, tighten, var_name,
};
use crate::parse::parts;
use std::collections::{HashMap, HashSet};

/// Static non-negative upper bounds per basic block.
#[derive(Default)]
pub(crate) struct IndexBounds {
    global_max: HashMap<String, u32>,
    block_max: HashMap<String, HashMap<String, u32>>,
    zext_index: HashMap<String, (String, String)>,
}

impl IndexBounds {
    /// Analyze `def` and `body` to compute per-block index upper bounds.
    pub(crate) fn analyze(def: &str, body: &[(usize, String)]) -> Self {
        let mut a = Analyzer::new(def, body);
        a.run();
        IndexBounds {
            global_max: a.global_max,
            block_max: a.block_max,
            zext_index: a.zext_index,
        }
    }

    /// If `operand` is `%v` defined by `zext [nneg] iK %src to i32|i64` (`K <= 32`),
    /// return `("iK", "%src")` so dynamic index compares use the original word when the memory reader absorbs the extension.
    pub(crate) fn unwrap_zext_index(&self, operand: &str) -> Option<(String, String)> {
        let name = operand.trim().strip_prefix('%')?.trim_matches('"');
        self.zext_index.get(name).cloned()
    }

    /// Sound non-negative upper bound on `operand` in `block`, if proven.
    pub(crate) fn upper(&self, block: &str, operand: &str) -> Option<u32> {
        let tok = operand.trim();
        if let Ok(k) = tok.parse::<u32>() {
            return Some(k);
        }
        let name = tok.strip_prefix('%')?.trim_matches('"');
        self.block_max
            .get(block)
            .and_then(|m| m.get(name))
            .or_else(|| self.global_max.get(name))
            .copied()
    }
}

#[derive(Clone, Debug)]
pub(crate) struct DefInst {
    pub(crate) name: String,
    pub(crate) block: usize,
    pub(crate) op: String,
    pub(crate) rest: String,
}

struct BlockInfo {
    label: String,
    succs: Vec<usize>,
    cond: Option<(String, String, String)>,
}

struct Analyzer {
    blocks: Vec<BlockInfo>,
    block_idx: HashMap<String, usize>,
    defs: Vec<DefInst>,
    def_block: HashMap<String, usize>,
    icmps: HashMap<String, IcmpInfo>,
    global_max: HashMap<String, u32>,
    global_nonneg: HashSet<String>,
    global_nonzero: HashSet<String>,
    block_max: HashMap<String, HashMap<String, u32>>,
    zext_index: HashMap<String, (String, String)>,
}

impl Analyzer {
    fn new(def: &str, body: &[(usize, String)]) -> Self {
        let mut global_max = HashMap::new();
        let mut global_nonneg = HashSet::new();
        let mut global_nonzero = HashSet::new();
        parse_param_ranges(
            def,
            &mut global_max,
            &mut global_nonneg,
            &mut global_nonzero,
        );

        let mut blocks: Vec<BlockInfo> = Vec::new();
        let mut block_idx: HashMap<String, usize> = HashMap::new();
        let mut raw_succs: Vec<Vec<String>> = Vec::new();
        let mut defs = Vec::new();
        let mut def_block = HashMap::new();
        let mut icmps = HashMap::new();
        let mut zext_index = HashMap::new();

        fn push_block(
            blocks: &mut Vec<BlockInfo>,
            block_idx: &mut HashMap<String, usize>,
            raw_succs: &mut Vec<Vec<String>>,
            label: String,
        ) -> usize {
            let idx = blocks.len();
            block_idx.insert(label.clone(), idx);
            blocks.push(BlockInfo {
                label,
                succs: Vec::new(),
                cond: None,
            });
            raw_succs.push(Vec::new());
            idx
        }
        for (_, raw) in body {
            let text = crate::line::text(raw).unwrap_or_default().trim();
            if text.is_empty() || text == "}" {
                continue;
            }
            if !raw.starts_with(char::is_whitespace) {
                if let Some(lbl) = text.strip_suffix(':') {
                    push_block(
                        &mut blocks,
                        &mut block_idx,
                        &mut raw_succs,
                        lbl.trim_matches('"').into(),
                    );
                }
                continue;
            }
            let cur = match blocks.len().checked_sub(1) {
                Some(i) => i,
                None => push_block(&mut blocks, &mut block_idx, &mut raw_succs, String::new()),
            };
            if let Some((v, rhs)) = crate::line::assignment(text) {
                let (op, rest) = rhs.split_once(' ').unwrap_or((rhs, ""));
                if op == "icmp"
                    && let Some(info) = parse_icmp(rest)
                {
                    icmps.insert(v.clone(), info);
                } else if op == "zext"
                    && let Some((lhs, dst)) = rest
                        .strip_prefix("nneg ")
                        .unwrap_or(rest)
                        .split_once(" to ")
                    && matches!(dst.trim(), "i32" | "i64")
                    && let Some((sty, src)) = lhs.trim().split_once(' ')
                    && matches!(sty, "i8" | "i16" | "i32")
                {
                    zext_index.insert(v.clone(), (sty.to_string(), src.trim().to_string()));
                }
                def_block.insert(v.clone(), cur);
                defs.push(DefInst {
                    name: v,
                    block: cur,
                    op: op.into(),
                    rest: rest.into(),
                });
            } else if let Some(rest) = text.strip_prefix("br ") {
                let ps = parts(rest);
                if ps.len() == 1
                    && let Some(t) = ps[0].strip_prefix("label %")
                {
                    raw_succs[cur].push(t.trim_matches('"').to_string());
                } else if ps.len() == 3
                    && let (Some(c), Some(t), Some(f)) = (
                        ps[0].strip_prefix("i1 ").and_then(var_name),
                        ps[1].strip_prefix("label %"),
                        ps[2].strip_prefix("label %"),
                    )
                {
                    let (t, f) = (
                        t.trim_matches('"').to_string(),
                        f.trim_matches('"').to_string(),
                    );
                    raw_succs[cur].extend([t.clone(), f.clone()]);
                    blocks[cur].cond = Some((c.to_string(), t, f));
                }
            }
        }
        for (i, scs) in raw_succs.into_iter().enumerate() {
            for s in scs {
                if let Some(&j) = block_idx.get(&s)
                    && !blocks[i].succs.contains(&j)
                {
                    blocks[i].succs.push(j);
                }
            }
        }
        Analyzer {
            blocks,
            block_idx,
            defs,
            def_block,
            icmps,
            global_max,
            global_nonneg,
            global_nonzero,
            block_max: HashMap::new(),
            zext_index,
        }
    }

    fn run(&mut self) {
        for _ in 0..16 {
            let mut changed = false;
            for d in &self.defs {
                changed |= eval_def(
                    d,
                    &self.icmps,
                    &mut self.global_max,
                    &mut self.global_nonneg,
                    &mut self.global_nonzero,
                );
            }
            if !changed {
                break;
            }
        }
        if self.blocks.is_empty() {
            return;
        }
        let (reachable, preds, dom) = self.compute_dom();
        for b in 0..self.blocks.len() {
            if !reachable[b] {
                continue;
            }
            let mut bmax = self.global_max.clone();
            let mut bnn = self.global_nonneg.clone();
            let mut bnz = self.global_nonzero.clone();
            for _ in 0..4 {
                self.apply_dom_guards(b, &dom, &preds, &mut bmax, &mut bnn, &mut bnz);
                for d in &self.defs {
                    if d.op != "phi" && dom[b][d.block] {
                        eval_def(d, &self.icmps, &mut bmax, &mut bnn, &mut bnz);
                    }
                }
                self.apply_loop_bounds(b, &dom, &preds, &mut bmax, &mut bnn, &bnz);
                for d in &self.defs {
                    if d.op != "phi" && dom[b][d.block] {
                        eval_def(d, &self.icmps, &mut bmax, &mut bnn, &mut bnz);
                    }
                }
            }
            self.block_max.insert(self.blocks[b].label.clone(), bmax);
        }
    }

    fn compute_dom(&self) -> (Vec<bool>, Vec<Vec<usize>>, Vec<Vec<bool>>) {
        let n = self.blocks.len();
        let mut reachable = vec![false; n];
        let mut stack = vec![0usize];
        reachable[0] = true;
        while let Some(u) = stack.pop() {
            for &v in &self.blocks[u].succs {
                if !reachable[v] {
                    reachable[v] = true;
                    stack.push(v);
                }
            }
        }
        let mut preds: Vec<Vec<usize>> = vec![Vec::new(); n];
        for u in 0..n {
            if reachable[u] {
                for &v in &self.blocks[u].succs {
                    preds[v].push(u);
                }
            }
        }
        let mut dom: Vec<Vec<bool>> = vec![vec![true; n]; n];
        dom[0] = vec![false; n];
        dom[0][0] = true;
        loop {
            let mut changed = false;
            for b in 1..n {
                if !reachable[b] || preds[b].is_empty() {
                    continue;
                }
                let mut next = vec![true; n];
                for &p in &preds[b] {
                    for (k, slot) in next.iter_mut().enumerate() {
                        *slot &= dom[p][k];
                    }
                }
                next[b] = true;
                if next != dom[b] {
                    dom[b] = next;
                    changed = true;
                }
            }
            if !changed {
                return (reachable, preds, dom);
            }
        }
    }

    fn apply_dom_guards(
        &self,
        b: usize,
        dom: &[Vec<bool>],
        preds: &[Vec<usize>],
        bmax: &mut HashMap<String, u32>,
        bnn: &mut HashSet<String>,
        bnz: &mut HashSet<String>,
    ) {
        for d in 0..self.blocks.len() {
            if !dom[b][d] {
                continue;
            }
            let entries: Vec<usize> = preds[d].iter().copied().filter(|&p| !dom[p][d]).collect();
            let [p] = entries.as_slice() else {
                continue;
            };
            let Some((cond, t_lbl, f_lbl)) = &self.blocks[*p].cond else {
                continue;
            };
            if t_lbl == f_lbl {
                continue;
            }
            let taken = self.blocks[d].label == *t_lbl;
            let Some(ic) = self.icmps.get(cond) else {
                continue;
            };
            let ok_op = |tok: &str| match var_name(tok) {
                Some(n) => {
                    preds[d].len() == 1
                        || self
                            .def_block
                            .get(n)
                            .is_none_or(|&db| dom[*p][db] && db != d)
                }
                None => true,
            };
            if ok_op(&ic.lhs) && ok_op(&ic.rhs) {
                let pred = if taken { ic.pred } else { ic.pred.invert() };
                apply_cmp_fact(pred, ic.bits, &ic.lhs, &ic.rhs, bmax, bnn, bnz);
                apply_cmp_fact(pred.swap(), ic.bits, &ic.rhs, &ic.lhs, bmax, bnn, bnz);
            }
        }
    }

    fn apply_loop_bounds(
        &self,
        b: usize,
        dom: &[Vec<bool>],
        preds: &[Vec<usize>],
        bmax: &mut HashMap<String, u32>,
        bnn: &mut HashSet<String>,
        bnz: &HashSet<String>,
    ) {
        for d in &self.defs {
            if d.op != "phi" || !dom[b][d.block] {
                continue;
            }
            let Some((bits, edges)) = parse_phi_edges(&d.rest).filter(|(_, e)| e.len() == 2) else {
                continue;
            };
            for (init_e, back_e) in [(&edges[0], &edges[1]), (&edges[1], &edges[0])] {
                if let Some(m) =
                    self.loop_phi_bound(d, bits, init_e, back_e, dom, preds, bmax, bnn, bnz)
                {
                    tighten(bmax, &d.name, m);
                    if u64::from(m) < sign_bit(bits) {
                        bnn.insert(d.name.clone());
                    }
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn loop_phi_bound(
        &self,
        d: &DefInst,
        bits: u32,
        init_e: &(String, String),
        back_e: &(String, String),
        dom: &[Vec<bool>],
        preds: &[Vec<usize>],
        bmax: &HashMap<String, u32>,
        bnn: &HashSet<String>,
        bnz: &HashSet<String>,
    ) -> Option<u32> {
        let h = d.block;
        let init = parse_signed_const(&init_e.0, bits).filter(|&v| v >= 0)?;
        let next_name = var_name(&back_e.0)?;
        let (&latch, &pre) = (
            self.block_idx.get(&back_e.1)?,
            self.block_idx.get(&init_e.1)?,
        );
        if pre == latch
            || !dom[latch][h]
            || preds[h].len() != 2
            || !preds[h].contains(&pre)
            || !preds[h].contains(&latch)
        {
            return None;
        }
        let step_def = self
            .defs
            .iter()
            .find(|x| x.name == next_name && x.op == "add")?;
        let (abits, src, step) = parse_add_step(&step_def.rest)?;
        if abits != bits || src != d.name || step <= 0 {
            return None;
        }
        let (cond, t_lbl, f_lbl) = self.blocks[latch].cond.as_ref()?;
        let h_lbl = &self.blocks[h].label;
        let stay_taken = (t_lbl == h_lbl && f_lbl != h_lbl)
            .then_some(true)
            .or_else(|| (f_lbl == h_lbl && t_lbl != h_lbl).then_some(false))?;
        let ic = self.icmps.get(cond).filter(|i| i.bits == bits)?;
        let stay = if stay_taken {
            ic.pred
        } else {
            ic.pred.invert()
        };
        let (pred, lim) = if var_name(&ic.lhs) == Some(next_name) {
            (stay, ic.rhs.as_str())
        } else if var_name(&ic.rhs) == Some(next_name) {
            (stay.swap(), ic.lhs.as_str())
        } else {
            return None;
        };
        if let Some(lim_name) = var_name(lim)
            && let Some(&lb) = self.def_block.get(lim_name)
            && (!dom[h][lb] || lb == h)
        {
            return None;
        }
        let lim_max = max_of(lim, bits, bmax)?;
        let lim_nn = is_nonneg(lim, bits, bmax, bnn);
        let lim_nz = is_nonzero(lim, bits, bnz);
        let no_sover_slt = lim_max >= 1
            && u64::from(lim_max - 1)
                .checked_add(step as u64)
                .is_some_and(|v| v < sign_bit(bits));
        let no_sover_sle = u64::from(lim_max)
            .checked_add(step as u64)
            .is_some_and(|v| v < sign_bit(bits));
        match pred {
            Pred::Ult if lim_max >= 1 && init < i64::from(lim_max) => Some(lim_max - 1),
            Pred::Ule if init <= i64::from(lim_max) => Some(lim_max),
            Pred::Slt if lim_nn && no_sover_slt && init < i64::from(lim_max) => Some(lim_max - 1),
            Pred::Sle if lim_nn && no_sover_sle && init <= i64::from(lim_max) => Some(lim_max),
            Pred::Eq => Some(u32::try_from(init).ok()?.max(lim_max)),
            Pred::Ne if init == 0 && step == 1 && lim_max >= 1 && lim_nz => Some(lim_max - 1),
            _ => None,
        }
    }
}
