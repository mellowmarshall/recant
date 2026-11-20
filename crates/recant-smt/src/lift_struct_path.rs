//! The walk's state of the structural lift check ([`crate::lift_struct`]):
//! the store's ancillas, where each LLVM value of a path is, the reads of
//! values and operands, the freshness of an ancilla, and the copies of an
//! edge into a block's phis. Trusted code, with the rest of the check.

use crate::cert::Certificate;
use crate::lift_rules::{self, Matched, Template, operand};
use crate::llvm_ir::{Arg as LArg, Func};
use recant_lift::Lifted;
use recant_lift::ops;
use recant_syntax::ast::{Expr, ExprKind, Stmt, UpdateOp};
use std::collections::{BTreeMap, HashMap, HashSet};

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
    /// Each division chain matched, with its instance's lemmas
    /// ([`crate::rmir_div`]).
    pub(crate) chains: Vec<crate::rmir_div::Chain>,
    /// The store's variables, in order, and the inputs' count.
    pub(crate) vars: Vec<&'a str>,
    /// The headers (`Lifted::headers`) matched to a loop the walk met.
    pub(crate) met: Vec<usize>,
    /// Each unrolled iteration's copy of its loop's header: the header
    /// and the iteration.
    pub(crate) bounds: HashMap<String, crate::llvm_low64::Fact>,
    pub(crate) marks: HashMap<String, (String, usize)>,
}

/// Upper bound on AST nodes in any single cached [`Loc::Pure`] expression so
/// even an adversarial DAG of repeated pure operands is refused before
/// allocating an exponential expression tree.
const MAX_FOLDED_NODES: usize = 1024;

/// Where an LLVM value of the path is.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Loc {
    /// In this variable, while it holds it: a variable that [`Path::cur`]
    /// names holds the value `cur` gives (a loop's state variable, or an
    /// input or ancilla changed by a straight-line update in place, #258).
    Var(String),
    /// Nowhere: a folded pure expression, cached at definition with its node
    /// count and leaf `(var, llvm_val)` dependencies whose freshness in
    /// [`Path::cur`] is re-checked at every read in O(1) stack depth.
    Pure {
        expr: Expr,
        nodes: usize,
        deps: Vec<(String, String)>,
    },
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
    }
}

impl St<'_> {
    pub(crate) fn read(&self, p: &Path, a: &LArg) -> Result<Expr, String> {
        let mut deps = Vec::new();
        let (expr, _) = self.read_into(p, a, &mut deps)?;
        Ok(expr)
    }

    /// Read `a` on path `p`, returning its expression and AST node count while
    /// appending every leaf `(var, llvm_val)` dependency read (deduplicated)
    /// into `deps` and verifying each is still fresh in `p.cur` without
    /// recursive re-expansion of folded chains.
    fn read_into(
        &self,
        p: &Path,
        a: &LArg,
        deps: &mut Vec<(String, String)>,
    ) -> Result<(Expr, usize), String> {
        let n = match a {
            LArg::Local(n) => n,
            LArg::Int(k) => return Ok((ops::lit(*k as u32), 1)),
            LArg::Poison | LArg::Undef => return Ok((ops::lit(0), 1)),
        };
        match p.env.get(n).ok_or(format!("`%{n}` is not defined"))? {
            Loc::Var(x) => match p.cur.get(x) {
                Some(v) if v != n => Err(format!("`%{n}` is read after `{x}` was updated")),
                _ => {
                    let dep = (x.clone(), n.clone());
                    if !deps.contains(&dep) {
                        deps.push(dep);
                    }
                    Ok((ops::var(x), 1))
                }
            },
            Loc::Pure {
                expr,
                nodes,
                deps: leaf,
            } => {
                for (x, orig) in leaf {
                    if let Some(v) = p.cur.get(x)
                        && v != orig
                    {
                        return Err(format!("`%{orig}` is read after `{x}` was updated"));
                    }
                    let dep = (x.clone(), orig.clone());
                    if !deps.contains(&dep) {
                        deps.push(dep);
                    }
                }
                Ok((expr.clone(), *nodes))
            }
        }
    }

    /// The reads of `m`'s local operands, by placeholder.
    pub(crate) fn operands(&self, p: &Path, m: &Matched) -> Result<HashMap<String, Expr>, String> {
        let (map, _, _) = self.operands_with_deps(p, m)?;
        Ok(map)
    }

    /// The reads of `m`'s local operands, their node counts by placeholder,
    /// and their deduplicated leaf `(var, llvm_val)` dependencies.
    #[allow(clippy::type_complexity)]
    fn operands_with_deps(
        &self,
        p: &Path,
        m: &Matched,
    ) -> Result<
        (
            HashMap<String, Expr>,
            HashMap<String, usize>,
            Vec<(String, String)>,
        ),
        String,
    > {
        let mut map = HashMap::new();
        let mut sizes = HashMap::new();
        let mut deps = Vec::new();
        for (j, (a, _)) in m.args.iter().enumerate() {
            if let LArg::Local(_) = a {
                let (expr, nodes) = self.read_into(p, a, &mut deps)?;
                let key = operand(j);
                sizes.insert(key.clone(), nodes);
                map.insert(key, expr);
            }
        }
        Ok((map, sizes, deps))
    }

    /// Resolve a pure `Template::Expr` rule into a cached [`Loc::Pure`] value
    /// on path `p`, verifying operand freshness and bounding the folded node
    /// count before allocating the substituted expression.
    pub(crate) fn fold_pure(&self, p: &Path, name: &str, m: &Matched) -> Result<Loc, String> {
        let e = match &m.template {
            Template::Expr(e) => e,
            Template::Load(_) => {
                return Err(format!("`%{name}`: a run-time load in an in-place loop"));
            }
            _ => return Err(format!("`%{name}`: a division in a loop")),
        };
        let (map, sizes, deps) = self.operands_with_deps(p, m)?;
        let nodes = subst_nodes(e, &sizes);
        if nodes > MAX_FOLDED_NODES {
            return Err(format!(
                "`%{name}`: folded expression exceeds {MAX_FOLDED_NODES} nodes ({nodes})"
            ));
        }
        let expr = lift_rules::subst(e, &|x| map.get(x).cloned());
        Ok(Loc::Pure { expr, nodes, deps })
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
