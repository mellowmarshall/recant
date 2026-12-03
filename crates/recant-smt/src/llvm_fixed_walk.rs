//! [`crate::llvm_fixed`]'s walk (#1031): trusted code, written apart from
//! the lifter's (`recant_lift::fixed_walk`), on the instructions
//! [`crate::llvm_fixed_ins`] parsed. The rules are the lifter's module
//! documentation (`recant_lift::fixed`).

use crate::llvm_fixed_ins::{Ins, Opnd};
use crate::llvm_fixed_mem::{self as m, Arr, Mem, Text, V, spelled};
use crate::llvm_fixed_step::mask;
use crate::llvm_trip_fold::copy_name;
use std::collections::{BTreeMap, HashMap};

/// A block: its label and its lines (number, text, parsed or why not).
pub(crate) struct Block {
    pub(crate) label: String,
    pub(crate) lines: Vec<(usize, String, Result<Ins, String>)>,
}

/// Values and bytes.
#[derive(Clone)]
pub(crate) struct At {
    pub(crate) vals: HashMap<String, V>,
    pub(crate) mem: Mem,
}

/// An arm at its join: last block run, last block written, state.
type Arm = (usize, String, At);

pub(crate) struct Walker<'a> {
    ir: &'a str,
    pub(crate) blocks: &'a [Block],
    pub(crate) join: Vec<Option<usize>>,
    pub(crate) arrs: Vec<Arr>,
    pub(crate) text: Text,
    pub(crate) names: HashMap<String, usize>,
    labels: HashMap<String, usize>,
    pub(crate) runs: usize,
    /// How deep in branches' arms the walk is.
    pub(crate) depth: usize,
    /// Cross-visit CSE cache for pure integer instructions in the current stem block.
    pub(crate) seen: BTreeMap<String, (V, usize)>,
    pub(crate) seen_block: usize,
}

impl<'a> Walker<'a> {
    pub(crate) fn new(
        ir: &'a str,
        blocks: &'a [Block],
        join: Vec<Option<usize>>,
        arrs: Vec<Arr>,
        text: Text,
    ) -> Self {
        Walker {
            ir,
            blocks,
            join,
            arrs,
            text,
            names: HashMap::new(),
            labels: HashMap::new(),
            runs: 0,
            depth: 0,
            seen: BTreeMap::new(),
            seen_block: 0,
        }
    }

    /// Resolve operand `o`, loading constant global `@g` on first pointer use.
    pub(crate) fn resolve(&mut self, o: &Opnd, w: Option<u32>, at: &At) -> Result<V, String> {
        if let (Opnd::Global(g), None) = (o, w) {
            if let Some(k) = self
                .arrs
                .iter()
                .position(|a| a.init.is_some() && a.name == *g)
            {
                return Ok(V::P(k, 0));
            }
            let bytes = crate::llvm_table::read(self.ir, g)?;
            let size =
                u32::try_from(bytes.len()).map_err(|_| format!("a global `@{g}` of 2^32 bytes"))?;
            self.arrs.push(Arr {
                name: g.clone(),
                size,
                local: false,
                ro: true,
                wo: false,
                tagged: false,
                init: Some(bytes),
            });
            return Ok(V::P(self.arrs.len() - 1, 0));
        }
        self.val(o, w, at)
    }

    pub(crate) fn val(&self, o: &Opnd, w: Option<u32>, at: &At) -> Result<V, String> {
        match (o, w) {
            (Opnd::Local(n), _) => at
                .vals
                .get(n)
                .cloned()
                .ok_or(format!("`%{n}`, which no line the walk ran defines")),
            (Opnd::Null, None) => Ok(V::Nul),
            (Opnd::Undef, Some(_)) => Ok(V::U),
            (Opnd::Lit(k), Some(128)) => Ok(V::K128(*k as u128)),
            (Opnd::Lit(k), Some(w)) => Ok(V::K(*k as u64 & mask(w), w)),
            _ => Err(format!("an operand `{o:?}` the walk does not read")),
        }
    }

    fn label(&mut self, b: usize) -> String {
        let l = self.blocks[b].label.clone();
        let k = self.labels.entry(l.clone()).or_default();
        *k += 1;
        copy_name(&l, *k - 1)
    }

    pub(crate) fn name(&mut self, v: &str) -> String {
        let k = self.names.entry(v.to_string()).or_default();
        *k += 1;
        copy_name(v, *k - 1)
    }

    fn first(&self, b: usize) -> usize {
        self.blocks[b].lines.first().map_or(0, |l| l.0)
    }

    fn find(&self, l: &str, n: usize) -> Result<usize, String> {
        let at = self.blocks.iter().position(|b| b.label == l);
        at.ok_or_else(|| format!("line {n}: a branch to a missing label `%{l}`"))
    }

    /// Walk from the entry with values `vals`.
    pub(crate) fn start(&mut self, vals: HashMap<String, V>) -> Result<(), String> {
        let l = self.label(0);
        self.text.blocks.push((l, Vec::new()));
        let at = At {
            vals,
            mem: Mem::new(),
        };
        match self.go(at, 0, None, &mut Vec::new())? {
            None => Ok(()),
            Some(_) => Err(format!(
                "line {}: a walk that ends at no `ret`",
                self.first(0)
            )),
        }
    }

    /// The walk from block `b` (entered from `pred`, or from the arms
    /// `arms` of a join) to the innermost stop or the `ret`.
    fn go(
        &mut self,
        mut at: At,
        mut b: usize,
        mut pred: Option<Result<usize, Vec<Arm>>>,
        stops: &mut Vec<usize>,
    ) -> Result<Option<Arm>, String> {
        let mut last = b;
        loop {
            if stops.last() == Some(&b) {
                return Ok(Some((last, self.text.here(), at)));
            }
            let n = self.first(b);
            if stops.contains(&b) {
                return Err(format!(
                    "line {n}: a branch's arm that leaves for an outer join"
                ));
            }
            self.runs += 1;
            if self.runs > 4096 {
                return Err(format!("line {n}: more than 4096 blocks run"));
            }
            at = self.enter(at, b, pred.take())?;
            let lines = &self.blocks[b].lines;
            let (tail, body) = lines
                .split_last()
                .ok_or(format!("line {n}: an empty block"))?;
            for (k, _, ins) in body {
                match ins {
                    Ok(Ins::Phi(..)) => {}
                    Ok(i) => self
                        .step(&mut at, i)
                        .map_err(|e| format!("line {k}: {e}"))?,
                    Err(e) => return Err(format!("line {k}: {e}")),
                }
            }
            let tn = tail.0;
            let e = |x: String| format!("line {tn}: {x}");
            let to = match &tail.2 {
                Ok(Ins::Ret(_)) if !stops.is_empty() => {
                    return Err(e("a `ret` inside a branch's arm".into()));
                }
                Ok(Ins::Ret(r)) => {
                    m::finals(&mut self.text, &at.mem, &self.arrs).map_err(e)?;
                    let line = match r {
                        None => "ret void".to_string(),
                        Some((t, v)) => {
                            let x = self
                                .val(v, crate::llvm_fixed_ins::int_type(t).or(Some(0)), &at)
                                .map_err(e)?;
                            format!("ret {t} {}", spelled(&x).map_err(e)?)
                        }
                    };
                    self.text.put(line).map_err(e)?;
                    return Ok(None);
                }
                Ok(Ins::Jump(l)) => l.clone(),
                Ok(Ins::Branch(c, t, f)) => match self.val(c, Some(1), &at).map_err(e)? {
                    V::K(k, _) => {
                        if k == 1 {
                            t.clone()
                        } else {
                            f.clone()
                        }
                    }
                    V::T(..) if t == f => t.clone(),
                    V::T(c, _) => {
                        let arms = (self.find(t, tn)?, self.find(f, tn)?);
                        let (j, got) = self.split(at, (b, tn), &c, arms, stops)?;
                        pred = Some(Err(got));
                        at = At {
                            vals: HashMap::new(),
                            mem: Mem::new(),
                        };
                        last = b;
                        b = j;
                        continue;
                    }
                    V::U => return Err(e(m::UNDEF.into())),
                    _ => return Err(e("a branch on a pointer".into())),
                },
                Ok(_) => return Err(e(format!("the walk reaches `{}`", tail.1))),
                Err(x) => return Err(e(x.clone())),
            };
            last = b;
            pred = Some(Ok(b));
            b = self.find(&to, tn)?;
        }
    }

    /// A branch on data `c` from block `b` (line `n`) to arms `t`, `f`.
    fn split(
        &mut self,
        at: At,
        (b, n): (usize, usize),
        c: &str,
        (t, f): (usize, usize),
        stops: &mut Vec<usize>,
    ) -> Result<(usize, Vec<Arm>), String> {
        let j = self.join[b].ok_or(format!("line {n}: a branch whose arms never join"))?;
        if stops.contains(&j) {
            return Err(format!(
                "line {n}: a branch that joins at an outer branch's join"
            ));
        }
        let jl = self.label(j);
        let lt = if t == j { jl.clone() } else { self.label(t) };
        let lf = if f == j { jl.clone() } else { self.label(f) };
        let from = self.text.here();
        self.text
            .put(format!("br i1 {c}, label %{lt}, label %{lf}"))?;
        let mut arms = Vec::new();
        for (arm, l) in [(t, lt), (f, lf)] {
            if arm == j {
                arms.push((b, from.clone(), at.clone()));
                continue;
            }
            self.text.blocks.push((l, Vec::new()));
            stops.push(j);
            self.depth += 1;
            let end = self.go(at.clone(), arm, Some(Ok(b)), stops)?;
            self.depth -= 1;
            stops.pop();
            let end = end.ok_or(format!("line {n}: an arm that returns"))?;
            self.text.put(format!("br label %{jl}"))?;
            arms.push(end);
        }
        self.text.blocks.push((jl, Vec::new()));
        Ok((j, arms))
    }

    /// Pick the incoming value of phi `p` from block `from`.
    fn pick_phi(&mut self, p: &Ins, from: usize, st: &At, n: usize) -> Result<V, String> {
        let Ins::Phi(_, width, edges) = p else {
            return Err(format!("line {n}: a phi"));
        };
        let l = &self.blocks[from].label;
        let (o, _) = edges
            .iter()
            .find(|(_, x)| x == l)
            .ok_or(format!("line {n}: a phi with no edge from `%{l}`"))?;
        self.resolve(o, *width, st)
            .map_err(|e| format!("line {n}: {e}"))
    }

    /// The state in block `b` after its phis.
    fn enter(
        &mut self,
        at: At,
        b: usize,
        pred: Option<Result<usize, Vec<Arm>>>,
    ) -> Result<At, String> {
        let phis: Vec<(usize, Ins)> = self.blocks[b]
            .lines
            .iter()
            .filter_map(|(n, _, i)| match i {
                Ok(p @ Ins::Phi(..)) => Some((*n, p.clone())),
                _ => None,
            })
            .collect();
        match pred {
            None if !phis.is_empty() => {
                Err(format!("line {}: a phi in the entry block", phis[0].0))
            }
            None => Ok(at),
            Some(Ok(p)) => {
                let mut got = Vec::new();
                for (n, i) in &phis {
                    let Ins::Phi(d, ..) = i else { continue };
                    got.push((d.clone(), self.pick_phi(i, p, &at, *n)?));
                }
                let mut at = at;
                at.vals.extend(got);
                Ok(at)
            }
            Some(Err(arms)) => {
                let (x, y) = (&arms[0], &arms[1]);
                let mut at = x.2.clone();
                for (n, i) in &phis {
                    let Ins::Phi(d, width, _) = i else { continue };
                    let (a, c) = (
                        self.pick_phi(i, x.0, &x.2, *n)?,
                        self.pick_phi(i, y.0, &y.2, *n)?,
                    );
                    if a == c {
                        at.vals.insert(d.clone(), a);
                        continue;
                    }
                    let e = |s: String| format!("line {n}: {s}");
                    let (sa, sc) = (spelled(&a).map_err(e)?, spelled(&c).map_err(e)?);
                    let ty = match width {
                        Some(w) => format!("i{w}"),
                        None => "ptr".into(),
                    };
                    let name = self.name(d);
                    self.text
                        .put(format!(
                            "%{name} = phi {ty} [ {sa}, %{} ], [ {sc}, %{} ]",
                            x.1, y.1
                        ))
                        .map_err(e)?;
                    if *width == Some(8)
                        && let (V::K(ca, 8), V::K(cb, 8)) = (&a, &c)
                        && (*ca as u8) != (*cb as u8)
                    {
                        self.text
                            .tag_phis
                            .insert(format!("%{name}"), (x.1.clone(), y.1.clone()));
                    }
                    at.vals
                        .insert(d.clone(), V::T(format!("%{name}"), width.unwrap_or(0)));
                }
                let n = self.first(b);
                let mems = (&x.2.mem, &y.2.mem, &self.arrs[..]);
                at.mem = crate::llvm_fixed_join::join(&mut self.text, mems, (&x.1, &y.1))
                    .map_err(|e| format!("line {n}: {e}"))?;
                Ok(at)
            }
        }
    }
}
