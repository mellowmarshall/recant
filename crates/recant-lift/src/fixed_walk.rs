//! `crate::fixed`'s walk (#1031): the blocks run on known values, each
//! instruction evaluated or written, branches on data walked arm by arm
//! to their join. The rules are `crate::fixed`'s module documentation.

use crate::fixed::{Blk, MAX_VISITS, targets};
use crate::fixed_mem::{self as mem, Array, Cells, Out};
use crate::fixed_val::{self as val, Env, Val, operand, width};
use crate::trip_fold::copy_name;
use std::collections::HashMap;

/// The values and bytes at a point of the walk.
#[derive(Clone)]
pub(crate) struct State {
    pub(crate) env: Env,
    pub(crate) cells: Cells,
}

/// An arm of a branch on data at its join: its last block, its last
/// block written, its state.
type Arm = (usize, String, State);

/// Where the walk enters a block from: the entry, a block, or the arms
/// of a branch on data.
enum From {
    Entry,
    Edge(usize),
    Join(Vec<Arm>),
}

/// A refusal at rustc's line.
pub(crate) type Fail = (usize, String);

/// The walk of one function.
pub(crate) struct Walk<'a> {
    ir: &'a str,
    bs: &'a [Blk],
    block_idx: HashMap<&'a str, usize>,
    ipdom: Vec<Option<usize>>,
    pub(crate) arrays: Vec<Array>,
    /// Constant global tables loaded by name and byte initializer.
    pub(crate) tables: Vec<(String, Vec<u8>)>,
    /// The text written.
    pub(crate) out: Out,
    pub(crate) runs: HashMap<String, usize>,
    labels: HashMap<String, usize>,
    pub(crate) visits: usize,
    /// The branches on data whose arms the walk is in.
    pub(crate) arms: usize,
    /// Cross-visit CSE cache for pure integer instructions in the current stem block.
    pub(crate) cse: HashMap<String, (Val, usize)>,
    pub(crate) cse_block: usize,
}

impl<'a> Walk<'a> {
    pub(crate) fn new(ir: &'a str, bs: &'a [Blk], arrays: Vec<Array>, out: Out) -> Self {
        let mut block_idx = HashMap::with_capacity(bs.len());
        for (i, b) in bs.iter().enumerate() {
            block_idx.entry(b.0.as_str()).or_insert(i);
        }
        let ipdom = post_dominators(bs, &block_idx);
        Walk {
            ir,
            bs,
            block_idx,
            ipdom,
            arrays,
            tables: Vec::new(),
            out,
            runs: HashMap::new(),
            labels: HashMap::new(),
            visits: 0,
            arms: 0,
            cse: HashMap::new(),
            cse_block: 0,
        }
    }

    /// Resolve a pointer operand (`%local`, `null`, or constant global `@g`).
    pub(crate) fn ptr_operand(&mut self, o: &str, env: &Env) -> Result<Val, String> {
        let tok = o.trim().trim_end_matches(',');
        if let Some(g) = tok.strip_prefix('@') {
            if let Some(idx) = self.tables.iter().position(|(n, _)| n == g) {
                return Ok(Val::Table(idx, 0));
            }
            let bs = crate::table::bytes(self.ir, g)?;
            u32::try_from(bs.len()).map_err(|_| format!("a global `@{g}` of 2^32 bytes"))?;
            self.tables.push((g.to_string(), bs));
            return Ok(Val::Table(self.tables.len() - 1, 0));
        }
        operand(tok, None, env)
    }

    /// Walk from the entry with the integer parameters `ints`.
    pub(crate) fn run(&mut self, ints: Vec<(String, Val)>) -> Result<(), Fail> {
        let mut env: Env = ints.into_iter().collect();
        for (k, a) in self.arrays.iter().enumerate() {
            env.insert(a.name.clone(), Val::Ptr(k, 0));
        }
        let cells = self
            .arrays
            .iter()
            .map(|a| vec![None; a.bytes as usize])
            .collect();
        let label = self.label(0);
        self.out.open(label);
        let end = self.walk(State { env, cells }, 0, From::Entry, &mut Vec::new())?;
        match end {
            None => Ok(()),
            Some(_) => Err((self.line(0), "a walk that ends at no `ret`".into())),
        }
    }

    /// The first line of block `b`.
    fn line(&self, b: usize) -> usize {
        self.bs[b].1.first().map_or(0, |l| l.0)
    }

    /// The label of block `b`'s next written copy.
    fn label(&mut self, b: usize) -> String {
        let l = &self.bs[b].0;
        let k = self.labels.entry(l.clone()).or_insert(0);
        *k += 1;
        copy_name(l, *k - 1)
    }

    /// The name of value `v`'s next run.
    pub(crate) fn run_name(&mut self, v: &str) -> String {
        let k = self.runs.entry(v.to_string()).or_insert(0);
        *k += 1;
        copy_name(v, *k - 1)
    }

    fn block(&self, l: &str, n: usize) -> Result<usize, Fail> {
        self.block_idx
            .get(l)
            .copied()
            .ok_or_else(|| (n, format!("a branch to a missing label `%{l}`")))
    }

    /// Walk from block `at` until the innermost of `stops` (`Some`: the
    /// state there, the last block run and the last block written) or the
    /// `ret` (`None`).
    fn walk(
        &mut self,
        mut st: State,
        mut at: usize,
        mut from: From,
        stops: &mut Vec<usize>,
    ) -> Result<Option<(State, usize, String)>, Fail> {
        let mut prev = at;
        loop {
            if stops.last() == Some(&at) {
                return Ok(Some((st, prev, self.out.last())));
            }
            let n = self.line(at);
            if stops.contains(&at) {
                return Err((n, "a branch's arm that leaves for an outer join".into()));
            }
            self.visits += 1;
            if self.visits > MAX_VISITS {
                return Err((n, format!("more than {MAX_VISITS} blocks run")));
            }
            st = self.phis(st, at, from)?;
            let lines = &self.bs[at].1;
            let Some(((tn, term), body)) = lines.split_last() else {
                return Err((n, "an empty block".into()));
            };
            for (n, ins) in body.iter().filter(|(_, t)| !t.contains(" = phi ")) {
                self.inst(&mut st, *n, ins)?;
            }
            let tn = *tn;
            let ws: Vec<&str> = term.split_whitespace().collect();
            let next = match ws.as_slice() {
                ["ret", ..] if !stops.is_empty() => {
                    return Err((tn, "a `ret` inside a branch's arm".into()));
                }
                ["ret", rest @ ..] => {
                    mem::finals(&mut self.out, tn, &st.cells, &self.arrays).map_err(|e| (tn, e))?;
                    let ret = match rest {
                        ["void"] => "ret void".to_string(),
                        [t, v] => {
                            let x = operand(v, Some(width(t).unwrap_or(0)), &st.env);
                            format!(
                                "ret {t} {}",
                                val::text(&x.map_err(|e| (tn, e))?).map_err(|e| (tn, e))?
                            )
                        }
                        _ => return Err((tn, format!("`{term}`"))),
                    };
                    self.out.emit(tn, ret).map_err(|e| (tn, e))?;
                    return Ok(None);
                }
                ["br", "label", _] => targets(term)[0].clone(),
                ["br", "i1", c, ..] => {
                    let ls = targets(term);
                    match operand(c, Some(1), &st.env).map_err(|e| (tn, e))? {
                        Val::Int(k, _) => ls[usize::from(k == 0)].clone(),
                        Val::Data(..) if ls[0] == ls[1] => ls[0].clone(),
                        Val::Data(c, _) => {
                            let (t, f) = (self.block(&ls[0], tn)?, self.block(&ls[1], tn)?);
                            let (j, arms) = self.diamond(st, (at, tn), &c, (t, f), stops)?;
                            from = From::Join(arms);
                            st = State {
                                env: Env::new(),
                                cells: Vec::new(),
                            };
                            prev = at;
                            at = j;
                            continue;
                        }
                        Val::Undef => return Err((tn, crate::fixed_val::UNDEF.into())),
                        _ => return Err((tn, "a branch on a pointer".into())),
                    }
                }
                _ => return Err((tn, format!("the walk reaches `{term}`"))),
            };
            prev = at;
            from = From::Edge(at);
            at = self.block(&next, tn)?;
        }
    }

    /// A branch on data `%c` from block `at`: the branch written, each arm
    /// walked to the join; the join and the arms.
    fn diamond(
        &mut self,
        st: State,
        (at, n): (usize, usize),
        c: &str,
        (t, f): (usize, usize),
        stops: &mut Vec<usize>,
    ) -> Result<(usize, Vec<Arm>), Fail> {
        let j = self.ipdom[at].ok_or_else(|| (n, "a branch whose arms never join".to_string()))?;
        if stops.contains(&j) {
            return Err((n, "a branch that joins at an outer branch's join".into()));
        }
        let jl = self.label(j);
        let mut ls = Vec::new();
        for arm in [t, f] {
            ls.push(if arm == j {
                jl.clone()
            } else {
                self.label(arm)
            });
        }
        let here = self.out.last();
        let br = format!("br i1 {c}, label %{}, label %{}", ls[0], ls[1]);
        self.out.emit(n, br).map_err(|e| (n, e))?;
        let mut arms = Vec::new();
        for (arm, l) in [t, f].into_iter().zip(ls) {
            if arm == j {
                arms.push((at, here.clone(), st.clone()));
                continue;
            }
            self.out.open(l);
            stops.push(j);
            self.arms += 1;
            let r = self.walk(st.clone(), arm, From::Edge(at), stops)?;
            self.arms -= 1;
            stops.pop();
            let (s, last, written) = r.ok_or_else(|| (n, "an arm that returns".to_string()))?;
            self.out
                .emit(n, format!("br label %{jl}"))
                .map_err(|e| (n, e))?;
            arms.push((last, written, s));
        }
        self.out.open(jl);
        Ok((j, arms))
    }

    /// Pick the incoming value of phi `t` from block `from`.
    fn phi_edge(
        &mut self,
        t: &str,
        from: usize,
        env: &Env,
        n: usize,
    ) -> Result<(Val, String), Fail> {
        let (_, rhs) = t.split_once(" = phi ").ok_or((n, "a phi".to_string()))?;
        let (ty, edges) = rhs.split_once(' ').ok_or((n, "a phi".to_string()))?;
        let w = if ty == "ptr" {
            None
        } else {
            Some(width(ty).ok_or((n, format!("a phi of `{ty}`")))?)
        };
        let label = self.bs[from].0.clone();
        for e in edges.split("],") {
            let e = e
                .trim()
                .trim_start_matches('[')
                .trim_end_matches(']')
                .trim();
            if let Some((v, l)) = e.split_once(", %")
                && l.trim() == label
            {
                let got = match w {
                    None => self.ptr_operand(v, env),
                    Some(_) => operand(v, w, env),
                };
                return Ok((got.map_err(|e| (n, e))?, ty.to_string()));
            }
        }
        Err((n, format!("a phi with no edge from `%{label}`")))
    }

    /// The state in block `at` after its phis, from `from`.
    fn phis(&mut self, st: State, at: usize, from: From) -> Result<State, Fail> {
        let phis: Vec<(usize, String)> = self.bs[at]
            .1
            .iter()
            .filter(|(_, t)| t.contains(" = phi "))
            .cloned()
            .collect();
        match from {
            From::Entry if !phis.is_empty() => Err((phis[0].0, "a phi in the entry block".into())),
            From::Entry => Ok(st),
            From::Edge(p) => {
                let mut vals = Vec::new();
                for (n, t) in &phis {
                    vals.push((def(t), self.phi_edge(t, p, &st.env, *n)?.0));
                }
                let mut st = st;
                st.env.extend(vals);
                Ok(st)
            }
            From::Join(arms) => {
                let (a, b) = (&arms[0], &arms[1]);
                let mut st = a.2.clone();
                for (n, t) in &phis {
                    let ((x, ty), (y, _)) = (
                        self.phi_edge(t, a.0, &a.2.env, *n)?,
                        self.phi_edge(t, b.0, &b.2.env, *n)?,
                    );
                    let v = def(t);
                    if x == y {
                        st.env.insert(v, x);
                        continue;
                    }
                    let (tx, ty_) = (val::text(&x), val::text(&y));
                    let (tx, tyv) = (tx.map_err(|e| (*n, e))?, ty_.map_err(|e| (*n, e))?);
                    let name = self.run_name(&v);
                    let line =
                        format!("%{name} = phi {ty} [ {tx}, %{} ], [ {tyv}, %{} ]", a.1, b.1);
                    self.out.emit(*n, line).map_err(|e| (*n, e))?;
                    if ty == "i8"
                        && let (Val::Int(ca, 8), Val::Int(cb, 8)) = (&x, &y)
                        && (*ca as u8) != (*cb as u8)
                    {
                        self.out
                            .tag_phis
                            .insert(format!("%{name}"), (a.1.clone(), b.1.clone()));
                    }
                    st.env
                        .insert(v, Val::Data(format!("%{name}"), width(&ty).unwrap_or(0)));
                }
                let n = self.line(at);
                let cells = (&a.2.cells, &b.2.cells, &self.arrays[..]);
                st.cells = crate::fixed_merge::merge((&mut self.out, n), cells, (&a.1, &b.1))
                    .map_err(|e| (n, e))?;
                Ok(st)
            }
        }
    }
}

/// The value a line defines.
fn def(t: &str) -> String {
    t.split_once(" = ")
        .map_or("", |(d, _)| d)
        .trim_start_matches('%')
        .to_string()
}

fn post_dominators(bs: &[Blk], at: &HashMap<&str, usize>) -> Vec<Option<usize>> {
    let n = bs.len();
    let words = n.div_ceil(64);
    let succ: Vec<Vec<usize>> = bs
        .iter()
        .map(|b| {
            b.1.last().map_or(Vec::new(), |(_, t)| {
                targets(t)
                    .iter()
                    .filter_map(|l| at.get(l.as_str()).copied())
                    .collect()
            })
        })
        .collect();
    let exit: Vec<bool> = bs
        .iter()
        .map(|b| b.1.last().is_some_and(|(_, t)| t.starts_with("ret")))
        .collect();
    let mut full = vec![!0u64; words];
    if let Some(last) = full.last_mut()
        && !n.is_multiple_of(64)
    {
        *last = (1u64 << (n % 64)) - 1;
    }
    let mut pd: Vec<Vec<u64>> = (0..n)
        .map(|b| {
            if exit[b] {
                let mut row = vec![0u64; words];
                row[b / 64] |= 1u64 << (b % 64);
                row
            } else {
                full.clone()
            }
        })
        .collect();
    let mut changed = true;
    while changed {
        changed = false;
        for b in (0..n).rev().filter(|&b| !exit[b] && !succ[b].is_empty()) {
            for w in 0..words {
                let mut acc = !0u64;
                for &s in &succ[b] {
                    acc &= pd[s][w];
                }
                if w == b / 64 {
                    acc |= 1u64 << (b % 64);
                }
                if acc != pd[b][w] {
                    pd[b][w] = acc;
                    changed = true;
                }
            }
        }
    }
    let sizes: Vec<usize> = pd
        .iter()
        .map(|row| row.iter().map(|w| w.count_ones() as usize).sum())
        .collect();
    (0..n)
        .map(|b| {
            (0..n)
                .filter(|&d| d != b && (pd[b][d / 64] & (1u64 << (d % 64))) != 0 && sizes[d] < n)
                .max_by_key(|&d| sizes[d])
        })
        .collect()
}
