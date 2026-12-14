//! The walk's state of the structural lift check ([`crate::lift_struct`]):
//! the store's ancillas, where each LLVM value of a path is, the reads of
//! values and operands, the freshness of an ancilla, and the copies of an
//! edge into a block's phis. Trusted code, with the rest of the check.

use crate::cert::Certificate;
use crate::lift_rules::{self, Matched, Template, operand};
use crate::llvm_ir::{Arg as LArg, Func};
use recant_ast::ast::{Expr, ExprKind, Stmt, UpdateOp};
use recant_lift::Lifted;
use recant_lift::ops;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;

/// The walk's state.
pub(crate) struct St<'a> {
    pub(crate) f: &'a Func,
    pub(crate) l: &'a Lifted,
    pub(crate) index: HashMap<&'a str, usize>,
    pub(crate) ipdom: Vec<Option<usize>>,
    pub(crate) ancillas: HashSet<String>,
    pub(crate) scratch: HashSet<String>,
    pub(crate) value_vars: HashSet<String>,
    pub(crate) lemmas: BTreeMap<String, Certificate>,
    pub(crate) instances: usize,
    /// Cumulative newly allocated AST nodes cached in [`Loc::Pure`] across the
    /// check (shared identity folds add 0).
    pub(crate) pure_nodes: usize,
    /// Each division chain matched, with its instance's lemmas
    /// ([`crate::rmir_div`]).
    pub(crate) chains: Vec<crate::rmir_div::Chain>,
    /// The values' bounds in definition order: a shorter division
    /// chain's dividend bound ([`crate::llvm_div_bound`]).
    pub(crate) div_bounds: crate::llvm_div_bound::Bounds,
    /// The store's variables, in order, and the inputs' count.
    pub(crate) vars: Vec<&'a str>,
    /// The headers (`Lifted::headers`) matched to a loop the walk met.
    pub(crate) met: Vec<usize>,
    /// Each unrolled iteration's copy of its loop's header: the header
    /// and the iteration.
    pub(crate) bounds: HashMap<String, crate::llvm_low64::Fact>,
    pub(crate) marks: HashMap<String, (String, usize)>,
    /// Each in-place loop met, for a closed-form erase
    /// ([`crate::lift_struct_erase`]).
    pub(crate) seen: Vec<crate::lift_struct_erase::Seen>,
    /// Each callee's call site, by symbol ([`crate::lift_call`], #1026).
    pub(crate) sites: HashMap<String, crate::lift_call::Site>,
    /// Each call site matched: its callee and its value's ancilla.
    pub(crate) calls: Vec<(String, String, crate::lift_call::Site)>,
    /// The planned word groups and their walks ([`crate::lift_struct_wide`]).
    pub(crate) wide: crate::lift_struct_wide::Wide,
    /// The store loops, by header ([`crate::lift_store_loop`]).
    pub(crate) store_loops: HashMap<usize, crate::llvm_store_loop::StoreLoop>,
    /// The header of the store loop whose pass is being walked.
    pub(crate) pass: Option<usize>,
}

/// Upper bound on AST nodes in any single cached [`Loc::Pure`] expression so
/// even an adversarial DAG of repeated pure operands is refused before
/// allocating an exponential expression tree.
const MAX_FOLDED_NODES: usize = 1024;

/// Upper bound on total newly allocated [`Loc::Pure`] AST nodes across one
/// function check (identity folds share their operand's [`Rc`] and add 0).
const MAX_TOTAL_PURE_NODES: usize = 65_536;

/// Shared payload of a cached pure expression: its AST, precomputed node count,
/// and deduplicated leaf `(var, llvm_val)` dependencies.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PureVal {
    pub(crate) expr: Expr,
    pub(crate) nodes: usize,
    pub(crate) deps: Vec<(String, String)>,
}

/// Shared payload of a forwarded read-only run-time load (#683): its base,
/// effective length (0 for a slice), index AST, and leaf `(var, llvm_val)`
/// dependencies.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LoadVal {
    pub(crate) base: u32,
    pub(crate) len: u32,
    pub(crate) idx: Expr,
    pub(crate) deps: Vec<(String, String)>,
}

/// A return operand read at `Term::Ret`: an expression or a forwarded
/// read-only run-time load (#683).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum RetRead {
    Expr(Expr),
    Load { base: u32, len: u32, idx: Expr },
}

/// Where an LLVM value of the path is.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Loc {
    /// In this variable, while it holds it: a variable that [`Path::cur`]
    /// names holds the value `cur` gives (a loop's state variable, or an
    /// input or ancilla changed by a straight-line update in place, #258).
    Var(String),
    /// Nowhere: a folded pure expression, shared behind [`Rc`] so identity
    /// folds and branch clones retain no duplicate ASTs while re-checking leaf
    /// freshness in [`Path::cur`] at every read in O(1) stack depth.
    Pure(Rc<PureVal>),
    /// Forwarded read-only run-time load (#683): only readable at `Term::Ret`,
    /// where its copy statement is `out ^= m[base + bounded(idx)]`.
    Load(Rc<LoadVal>),
}

/// One path's facts.
#[derive(Clone)]
pub(crate) struct Path {
    pub(crate) env: HashMap<String, Loc>,
    /// Each variable that an update in place has changed, and the LLVM
    /// value it holds now: a loop's state variables, and the inputs and
    /// ancillas changed by straight-line updates (`lift_struct_update`;
    /// after a join whose arms leave different values, a value of no
    /// instruction). A variable not here holds the value it was written
    /// with.
    pub(crate) cur: HashMap<String, String>,
    pub(crate) written: HashSet<String>,
    /// The LLVM value each variable holds, where it is one.
    pub(crate) held: HashMap<String, String>,
    /// The branches taken: the condition and its arm.
    pub(crate) facts: Vec<(String, bool)>,
    /// The path stops the run (past an unrolling): it reaches no join.
    pub(crate) stopped: bool,
}

pub(crate) fn xor(x: &str, e: Expr) -> Stmt {
    recant_lift::walk::update(UpdateOp::Xor, x, e)
}

/// Exact node count of `lift_rules::subst(e, ...)` computed before allocating
/// the substituted tree, using saturating addition.
fn subst_nodes(e: &Expr, sizes: &HashMap<String, usize>) -> usize {
    match &e.kind {
        ExprKind::Lit(_) => 1,
        ExprKind::Var(n) => sizes.get(&n.text).copied().unwrap_or(1),
        ExprKind::Not(a) | ExprKind::Shift(_, a, _) => 1usize.saturating_add(subst_nodes(a, sizes)),
        ExprKind::Bin(_, a, b) => 1usize
            .saturating_add(subst_nodes(a, sizes))
            .saturating_add(subst_nodes(b, sizes)),
        ExprKind::Wide(_, args) => args
            .iter()
            .fold(1usize, |n, a| n.saturating_add(subst_nodes(a, sizes))),
    }
}

/// Verify that every leaf `(var, orig_llvm_val)` dependency is still fresh in `p.cur`.
fn check_deps_fresh(p: &Path, deps: &[(String, String)]) -> Result<(), String> {
    for (x, orig) in deps {
        if let Some(v) = p.cur.get(x)
            && v != orig
        {
            return Err(format!("`%{orig}` is read after `{x}` was updated"));
        }
    }
    Ok(())
}

/// Verify that `a` is defined and fresh on `p`, returning its AST node count
/// without cloning any [`Expr`].
fn check_arg_fresh(p: &Path, a: &LArg) -> Result<usize, String> {
    let LArg::Local(n) = a else {
        return Ok(1);
    };
    match p.env.get(n).ok_or(format!("`%{n}` is not defined"))? {
        Loc::Var(x) => match p.cur.get(x) {
            Some(v) if v != n => Err(format!("`%{n}` is read after `{x}` was updated")),
            _ => Ok(1),
        },
        Loc::Pure(pv) => {
            check_deps_fresh(p, &pv.deps)?;
            Ok(pv.nodes)
        }
        Loc::Load(_) => Err(format!(
            "`%{n}` is a forwarded load and may only be returned"
        )),
    }
}

impl St<'_> {
    pub(crate) fn read(&self, p: &Path, a: &LArg) -> Result<Expr, String> {
        let mut deps = Vec::new();
        self.read_into(p, a, &mut deps)
    }

    /// Read return operand `a` on path `p`: an expression, or a forwarded
    /// read-only run-time load (`Loc::Load`, #683) whose index dependencies
    /// are still fresh in `p.cur`.
    pub(crate) fn read_ret(&self, p: &Path, a: &LArg) -> Result<RetRead, String> {
        if let LArg::Local(n) = a
            && let Some(Loc::Load(lv)) = p.env.get(n)
        {
            check_deps_fresh(p, &lv.deps)?;
            return Ok(RetRead::Load {
                base: lv.base,
                len: lv.len,
                idx: lv.idx.clone(),
            });
        }
        Ok(RetRead::Expr(self.read(p, a)?))
    }

    /// Read `a` on path `p`, appending every leaf `(var, llvm_val)` dependency
    /// read (deduplicated) into `deps` and verifying each is still fresh in
    /// `p.cur` without recursive re-expansion of folded chains.
    fn read_into(
        &self,
        p: &Path,
        a: &LArg,
        deps: &mut Vec<(String, String)>,
    ) -> Result<Expr, String> {
        let n = match a {
            LArg::Local(n) => n,
            LArg::Int(k) => return Ok(ops::lit(*k as u32)),
            LArg::Poison | LArg::Undef => return Ok(ops::lit(0)),
        };
        match p.env.get(n).ok_or(format!("`%{n}` is not defined"))? {
            Loc::Var(x) => match p.cur.get(x) {
                Some(v) if v != n => Err(format!("`%{n}` is read after `{x}` was updated")),
                _ => {
                    let dep = (x.clone(), n.clone());
                    if !deps.contains(&dep) {
                        deps.push(dep);
                    }
                    Ok(ops::var(x))
                }
            },
            Loc::Pure(pv) => {
                check_deps_fresh(p, &pv.deps)?;
                for dep in &pv.deps {
                    if !deps.contains(dep) {
                        deps.push(dep.clone());
                    }
                }
                Ok(pv.expr.clone())
            }
            Loc::Load(_) => Err(format!(
                "`%{n}` is a forwarded load and may only be returned"
            )),
        }
    }

    /// The reads of `m`'s local operands, by placeholder.
    pub(crate) fn operands(&self, p: &Path, m: &Matched) -> Result<HashMap<String, Expr>, String> {
        let mut map = HashMap::new();
        let mut deps = Vec::new();
        for (j, (a, _)) in m.args.iter().enumerate() {
            if let LArg::Local(_) = a {
                map.insert(operand(j), self.read_into(p, a, &mut deps)?);
            }
        }
        Ok(map)
    }

    /// Resolve a pure `Template::Expr` rule into a shared [`Loc::Pure`] value
    /// on path `p`, sharing the operand's [`Rc<PureVal>`] directly across
    /// identity folds (e.g. `freeze`/`zext`) and enforcing per-expression and
    /// per-function node budgets before cloning or allocating any AST.
    pub(crate) fn fold_pure(&mut self, p: &Path, name: &str, m: &Matched) -> Result<Loc, String> {
        let e = match &m.template {
            Template::Expr(e) => e,
            Template::Load(_) => {
                return Err(format!("`%{name}`: a run-time load in an in-place loop"));
            }
            _ => return Err(format!("`%{name}`: a division in a loop")),
        };

        // Pre-check operand freshness and node counts without cloning any Expr.
        let mut sizes = HashMap::new();
        for (j, (a, _)) in m.args.iter().enumerate() {
            if let LArg::Local(_) = a {
                sizes.insert(operand(j), check_arg_fresh(p, a)?);
            }
        }

        // Identity fast path: if the template is a single placeholder pointing
        // to an already-cached `Loc::Pure(rc)`, reuse the `Rc` with 0 new AST
        // allocations (freshness of every local operand was already checked).
        if let ExprKind::Var(ph) = &e.kind {
            for (j, (a, _)) in m.args.iter().enumerate() {
                if operand(j) == ph.text
                    && let LArg::Local(src) = a
                    && let Some(Loc::Pure(rc)) = p.env.get(src)
                {
                    return Ok(Loc::Pure(Rc::clone(rc)));
                }
            }
        }

        let nodes = subst_nodes(e, &sizes);
        if nodes > MAX_FOLDED_NODES {
            return Err(format!(
                "`%{name}`: folded expression exceeds {MAX_FOLDED_NODES} nodes ({nodes})"
            ));
        }
        let total = self.pure_nodes.saturating_add(nodes);
        if total > MAX_TOTAL_PURE_NODES {
            return Err(format!(
                "`%{name}`: total folded expressions exceed {MAX_TOTAL_PURE_NODES} nodes ({total})"
            ));
        }

        let mut map = HashMap::new();
        let mut deps = Vec::new();
        for (j, (a, _)) in m.args.iter().enumerate() {
            if let LArg::Local(_) = a {
                let ph = operand(j);
                // Freshness of every local operand was already verified at this
                // instruction above (`check_arg_fresh`); record leaf
                // dependencies only for placeholders that survive in `e` so
                // algebraic zeroes (e.g. `x & 0 -> 0`) carry no stale dep.
                if ops::reads(e, &ph) {
                    map.insert(ph, self.read_into(p, a, &mut deps)?);
                }
            }
        }
        let expr = lift_rules::subst(e, &|x| map.get(x).cloned());
        self.pure_nodes = total;
        Ok(Loc::Pure(Rc::new(PureVal { expr, nodes, deps })))
    }

    /// Resolve a forwarded read-only run-time load into [`Loc::Load`] on path
    /// `p`, checking index operand freshness and node budgets before copying
    /// the index AST.
    pub(crate) fn fold_load(
        &mut self,
        p: &Path,
        name: &str,
        m: &Matched,
        base: u32,
        len: u32,
    ) -> Result<Loc, String> {
        let [idx_arg] = m.args.as_slice() else {
            return Err(format!(
                "`%{name}`: load has {} operands, not 1",
                m.args.len()
            ));
        };
        let nodes = check_arg_fresh(p, &idx_arg.0)?;
        if nodes > MAX_FOLDED_NODES {
            return Err(format!(
                "`%{name}`: forwarded load index exceeds {MAX_FOLDED_NODES} nodes ({nodes})"
            ));
        }
        let total = self.pure_nodes.saturating_add(nodes);
        if total > MAX_TOTAL_PURE_NODES {
            return Err(format!(
                "`%{name}`: total folded expressions exceed {MAX_TOTAL_PURE_NODES} nodes ({total})"
            ));
        }
        let mut deps = Vec::new();
        let idx = self.read_into(p, &idx_arg.0, &mut deps)?;
        self.pure_nodes = total;
        Ok(Loc::Load(Rc::new(LoadVal {
            base,
            len,
            idx,
            deps,
        })))
    }

    /// The ancilla of LLVM value `n`, checked fresh on path `p`.
    pub(crate) fn fresh(&self, p: &Path, n: &str) -> Result<String, String> {
        let v = self
            .l
            .values
            .get(n)
            .ok_or(format!("`%{n}` has no ancilla"))?;
        if !self.ancillas.contains(v) || self.scratch.contains(v) || p.written.contains(v) {
            return Err(format!("`%{n}`'s ancilla `{v}` is not a fresh ancilla"));
        }
        Ok(v.clone())
    }

    pub(crate) fn next<'s>(
        &self,
        stmts: &'s [Stmt],
        at: &mut usize,
        what: &str,
    ) -> Result<&'s Stmt, String> {
        let s = stmts.get(*at).ok_or(format!("no statement for {what}"))?;
        *at += 1;
        Ok(s)
    }

    /// The copies of the edge from block `from` into block `to`.
    pub(crate) fn copies(
        &self,
        p: &mut Path,
        (from, to): (usize, usize),
        stmts: &[Stmt],
        at: &mut usize,
    ) -> Result<(), String> {
        let label = &self.f.blocks[from].label;
        for phi in &self.f.blocks[to].phis {
            let (a, _) = phi
                .incoming
                .iter()
                .find(|(_, l)| l == label)
                .ok_or(format!("`%{}` has no entry for `%{label}`", phi.name))?;
            let v = self.fresh(p, &phi.name)?;
            let e = self.read(p, a)?;
            if ops::eval(&e) != Some(0) {
                let want = xor(&v, e);
                let got = self.next(stmts, at, &format!("the copy into `%{}`", phi.name))?;
                if *got != want {
                    return Err(format!(
                        "the copy into `%{}` from `%{label}` is not `{v} ^= ` its value",
                        phi.name
                    ));
                }
            }
            p.written.insert(v.clone());
            p.held.insert(v.clone(), phi.name.clone());
            p.env.insert(phi.name.clone(), Loc::Var(v));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llvm_ir::{self, Ins, Kind};

    #[test]
    fn identity_folds_share_large_pure_tree_via_rc_and_bound_total_nodes() {
        let ir = "\
target datalayout = \"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128\"
define noundef i32 @id_share(i32 noundef %a) unnamed_addr {
start:
  ret i32 %a
}
";
        let l = recant_lift::lift(ir, "id_share").expect("lifts");
        let f = llvm_ir::read(ir, "id_share").expect("reads");
        let mut st = St {
            f: &f,
            l: &l,
            index: HashMap::new(),
            ipdom: Vec::new(),
            ancillas: HashSet::new(),
            scratch: HashSet::new(),
            value_vars: HashSet::new(),
            lemmas: BTreeMap::new(),
            instances: 0,
            pure_nodes: 0,
            chains: Vec::new(),
            div_bounds: HashMap::new(),
            vars: vec!["x0"],
            met: Vec::new(),
            bounds: HashMap::new(),
            marks: HashMap::new(),
            seen: Vec::new(),
            sites: HashMap::new(),
            calls: Vec::new(),
            wide: crate::lift_struct_wide::Wide::new(Vec::new()),
            store_loops: HashMap::new(),
            pass: None,
        };
        let mut p = Path {
            env: HashMap::from([("a".into(), Loc::Var("x0".into()))]),
            cur: HashMap::new(),
            written: HashSet::new(),
            held: HashMap::from([("x0".into(), "a".into())]),
            facts: Vec::new(),
            stopped: false,
        };

        // Nine doubling adds build the largest permitted tree: 2^10 - 1 = 1,023 nodes.
        let mut prev = String::from("a");
        for i in 0..9 {
            let name = format!("d{i}");
            let ins = Ins {
                name: Some(name.clone()),
                width: 32,
                kind: Kind::Bin {
                    op: "add".into(),
                    flags: vec![],
                    a: LArg::Local(prev.clone()),
                    b: LArg::Local(prev),
                },
            };
            let m = lift_rules::matched(&ins).expect("add matches");
            let loc = st.fold_pure(&p, &name, &m).expect("fold_pure add");
            p.env.insert(name.clone(), loc);
            prev = name;
        }
        let Loc::Pure(rc_d8) = p.env.get("d8").expect("d8") else {
            panic!("d8 must be Loc::Pure");
        };
        let rc_d8 = Rc::clone(rc_d8);
        assert_eq!(rc_d8.nodes, 1023);
        assert_eq!(rc_d8.deps, vec![("x0".into(), "a".into())]);
        let nodes_before = st.pure_nodes;

        // 2,000 chained `freeze` hops reuse the exact same Rc<PureVal> with 0 new AST nodes.
        for i in 0..2_000 {
            let name = format!("f{i}");
            let ins = Ins {
                name: Some(name.clone()),
                width: 32,
                kind: Kind::Freeze(LArg::Local(prev)),
            };
            let m = lift_rules::matched(&ins).expect("freeze matches");
            let loc = st.fold_pure(&p, &name, &m).expect("fold_pure freeze");
            p.env.insert(name.clone(), loc);
            prev = name;
        }
        let Loc::Pure(rc_last) = p.env.get("f1999").expect("f1999") else {
            panic!("f1999 must be Loc::Pure");
        };
        assert!(
            Rc::ptr_eq(&rc_d8, rc_last),
            "freeze chain must share Rc<PureVal> without cloning AST"
        );
        assert_eq!(
            st.pure_nodes, nodes_before,
            "identity folds must allocate 0 additional AST nodes"
        );

        // Mutating leaf `x0` in `p.cur` must still refuse reads and further folds.
        p.cur.insert("x0".into(), "updated".into());
        let err_read = st
            .read(&p, &LArg::Local("f1999".into()))
            .expect_err("stale leaf read through shared Rc must fail");
        assert!(err_read.contains("was updated"), "{err_read}");
        let ins_next = Ins {
            name: Some("f2000".into()),
            width: 32,
            kind: Kind::Freeze(LArg::Local("f1999".into())),
        };
        let m_next = lift_rules::matched(&ins_next).expect("freeze matches");
        let err_fold = st
            .fold_pure(&p, "f2000", &m_next)
            .expect_err("stale leaf fold through shared Rc must fail");
        assert!(err_fold.contains("was updated"), "{err_fold}");

        // Non-identity fan-out from `d7` (511 nodes -> 513 nodes each) must hit
        // `MAX_TOTAL_PURE_NODES` before unbounded memory growth.
        p.cur.clear();
        let mut hit_cap = None;
        for i in 0..200 {
            let name = format!("u{i}");
            let ins = Ins {
                name: Some(name.clone()),
                width: 32,
                kind: Kind::Bin {
                    op: "xor".into(),
                    flags: vec![],
                    a: LArg::Local("d7".into()),
                    b: LArg::Int(1),
                },
            };
            let m = lift_rules::matched(&ins).expect("xor matches");
            match st.fold_pure(&p, &name, &m) {
                Ok(loc) => {
                    p.env.insert(name, loc);
                }
                Err(e) => {
                    hit_cap = Some(e);
                    break;
                }
            }
        }
        let err_cap = hit_cap.expect("non-identity fan-out must hit total node budget");
        assert!(
            err_cap.contains("total folded expressions exceed"),
            "{err_cap}"
        );
    }
}
