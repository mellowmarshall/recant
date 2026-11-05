//! The reversible embedding: the store is the inputs, the output and the
//! ancillas, all zero but the inputs. The program is the compute half `C`
//! (`crate::walk`), the copy `out ^= r` of the returned value, and the
//! uncompute half `inv(C)`: the statements of `C` inverted (core.bend's
//! `inv`) in reverse order. After `inv(C)` every ancilla is zero again, so
//! the run maps `(x, 0, 0)` to `(x, f(x), 0)` and leaves no garbage; run
//! backward it maps `(x, f(x), 0)` back to `(x, 0, 0)`.

use crate::cfg::Cfg;
use crate::error::Error;
use crate::llvm::Function;
use crate::relation::Header;
use crate::unroll::{self, Unrolled};
use crate::walk::{Role, Walk, ident, stmt, update};
use crate::{bound, parse};
use recant_mir::ir::Module;
use recant_mir::lower::lower;
use recant_mir::wf::{self, Checked, WfError};
use recant_syntax::ast::{Name, Procedure, Program, Stmt, StmtKind, UpdateOp};
use recant_syntax::check::MAIN;
use recant_syntax::span::Span;
use std::collections::BTreeMap;

/// The fuel a lifted program needs: one unit for `main` and one for the
/// loops it holds (they do not nest; an unrolled loop is no loop).
pub const FUEL: u32 = 2;

/// The name of the output variable.
pub const OUT: &str = "out";

/// What lifting a function cost.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stats {
    /// Instructions in the function's IR (phis and terminators included).
    pub llvm_instructions: usize,
    /// Ancilla variables. Nothing is uncomputed before the copy, so all of
    /// them may hold a word at once there: this is also the peak.
    pub ancillas: usize,
    /// Of those, the loops' state variables.
    pub carried: usize,
    /// Of those, the loops' iteration counters.
    pub counters: usize,
    /// Updates in the compute half (both arms of each `if` counted).
    pub compute: usize,
    /// Updates in the uncompute half (equal to `compute`).
    pub uncompute: usize,
    /// R-MIR instructions of the lowered module.
    pub rmir_instructions: usize,
}

/// A lifted function.
#[derive(Clone, Debug)]
pub struct Lifted {
    /// The program as a core syntax tree (one procedure, `main`).
    pub program: Program,
    /// The program in R-MIR.
    pub module: Module,
    /// The width of each input, in store order (the first variables). The
    /// program assumes each input is below `2^width` ([`Lifted::store`]
    /// cuts them).
    pub inputs: Vec<u32>,
    /// The width of the output.
    pub out_width: u32,
    /// What each ancilla holds, in store order (after the output).
    pub roles: Vec<Role>,
    /// The relation at the top of each loop, in the order the loops are
    /// emitted (`crate::relation`).
    pub headers: Vec<Header>,
    /// The loops unrolled, with the iterations each may run
    /// (`crate::unroll`): every loop of the function is one of these or
    /// has a header in [`Lifted::headers`].
    pub unrolled: Vec<Unrolled>,
    /// The rule each instruction outside loops is emitted by
    /// (`crate::rules`), by LLVM value: what the structural lift check
    /// matches (recant-smt `lift_struct`).
    pub rules: BTreeMap<String, &'static str>,
    /// The variable of each LLVM value the program holds (its ancilla),
    /// by LLVM value.
    pub values: BTreeMap<String, String>,
    /// The costs.
    pub stats: Stats,
}

impl Lifted {
    /// The store index of the output.
    pub fn out(&self) -> usize {
        self.inputs.len()
    }

    /// The start store: the inputs (each cut to its width), then zeros.
    pub fn store(&self, args: &[u32]) -> Vec<u32> {
        let mut s: Vec<u32> = args
            .iter()
            .zip(&self.inputs)
            .map(|(a, w)| a & crate::ops::mask(*w))
            .collect();
        s.resize(self.module.vars.len(), 0);
        s
    }

    /// The checked R-MIR module, for `recant_mir::interp::run` (`lift`
    /// already checked it once).
    pub fn checked(&self) -> Result<Checked<'_>, Vec<WfError>> {
        wf::check(&self.module)
    }
}

/// What the bound rules are, for a refusal (`crate::bound`).
const RULES: &str = "a constant trip count, or a word shifted to zero";

/// Lift function `@name` of the LLVM IR text `ir`. Loops of more than one
/// block are unrolled; a loop of one block is lifted in place, or unrolled
/// when it is not in place (`crate::unroll`).
pub fn lift(ir: &str, name: &str) -> Result<Lifted, Error> {
    let f = parse::function(ir, name)?;
    let mut plan = Vec::new();
    for lp in unroll::multi_block(&f)? {
        let block = f.blocks[lp.header].label.clone();
        let times = bound::bound(&f, &lp).ok_or_else(|| Error::Unstructured {
            func: f.name.clone(),
            msg: format!(
                "a loop of more than one block (`%{}` jumps back to `%{block}`) with no trip-count bound the lifter can state ({RULES})",
                unroll::latch_label(&f, &lp)
            ),
        })?;
        plan.push(Unrolled { block, times });
    }
    loop {
        let mut g = f.clone();
        for u in &plan {
            g = unroll::unroll(&g, &unroll::find(&g, &u.block)?, u.times)?;
        }
        // the instructions of each attempt, unrolled, charged once
        // (recant-meter, scripts/ship/tiers.md)
        let insts = g.blocks.iter().map(|b| b.phis.len() + b.insts.len() + 1);
        recant_meter::charge(recant_meter::Unit::Lift, insts.sum::<usize>() as u64);
        let (e, at) = match build(&g, plan.clone()) {
            Ok(l) => return Ok(l),
            Err(failed) => failed,
        };
        let (Error::NotInPlace { func, line, msg }, Some(b)) = (&e, at) else {
            return Err(e);
        };
        let block = g.blocks[b].label.clone();
        let times = match plan.iter().any(|u| u.block == block) {
            true => None,
            false => bound::bound(&f, &unroll::find(&f, &block)?),
        };
        let Some(times) = times else {
            return Err(Error::NotInPlace {
                func: func.clone(),
                line: *line,
                msg: format!(
                    "{msg}, and it has no trip-count bound the lifter can state ({RULES})"
                ),
            });
        };
        plan.push(Unrolled { block, times });
    }
}

/// Lift `f`, whose loops in `unrolled` are unrolled already; on a failure,
/// the loop block whose in-place lift failed, if one did.
fn build(f: &Function, unrolled: Vec<Unrolled>) -> Result<Lifted, (Error, Option<usize>)> {
    let cfg = Cfg::new(f).map_err(|e| (e, None))?;
    let inputs: Vec<String> = f
        .params
        .iter()
        .enumerate()
        .map(|(i, (p, _))| format!("in{i}_{}", ident(p)))
        .collect();
    let mut w = Walk::new(f, cfg, &inputs);
    w.iterations = unrolled
        .iter()
        .flat_map(|u| {
            (0..u.times).map(move |j| (unroll::copy_label(&u.block, j), (u.block.clone(), j)))
        })
        .collect();
    let compute = w.region(0, None).map_err(|e| (e, w.retry.get()))?;
    let ret = w
        .ret
        .take()
        .ok_or_else(|| (Error::Internal("no return".to_string()), None))?;
    let mut body = compute.clone();
    body.push(update(UpdateOp::Xor, OUT, ret));
    let uncompute = invert(&compute);
    body.extend(uncompute.iter().cloned());
    let name_of = |t: &str| Name {
        text: t.to_string(),
        span: Span::default(),
    };
    let store: Vec<&str> = inputs
        .iter()
        .map(String::as_str)
        .chain([OUT])
        .chain(w.ancillas.iter().map(|(v, _)| v.as_str()))
        .collect();
    let headers = w.tops.iter().map(|t| t.header(&store)).collect();
    let vars: Vec<Name> = store.iter().copied().map(name_of).collect();
    let program = Program {
        vars,
        procs: vec![Procedure {
            name: name_of(MAIN),
            body,
            span: Span::default(),
        }],
        span: Span::default(),
    };
    let module = lower(&program).map_err(|d| (Error::Internal(format!("{d:?}")), None))?;
    if let Err(e) = wf::check(&module) {
        return Err((Error::Internal(format!("{e:?}")), None));
    }
    let count = |r: Role| w.ancillas.iter().filter(|(_, x)| *x == r).count();
    let stats = Stats {
        llvm_instructions: f.instructions,
        ancillas: w.ancillas.len(),
        carried: count(Role::Carried),
        counters: count(Role::Counter),
        compute: updates(&compute),
        uncompute: updates(&uncompute),
        rmir_instructions: module.main.blocks.iter().map(|b| b.body.len()).sum(),
    };
    Ok(Lifted {
        program,
        module,
        inputs: f.params.iter().map(|(_, w)| *w).collect(),
        out_width: f.ret_width,
        roles: w.ancillas.iter().map(|(_, r)| *r).collect(),
        headers,
        unrolled,
        rules: w.rules.clone(),
        values: w
            .var_of
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect(),
        stats,
    })
}

/// The inverse of a statement list (core.bend `inv`): the inverted
/// statements in reverse order.
pub fn invert(body: &[Stmt]) -> Vec<Stmt> {
    body.iter().rev().map(invert_stmt).collect()
}

fn invert_stmt(s: &Stmt) -> Stmt {
    stmt(match &s.kind {
        StmtKind::Update { op, x, e } => StmtKind::Update {
            op: match op {
                UpdateOp::Add => UpdateOp::Sub,
                UpdateOp::Sub => UpdateOp::Add,
                UpdateOp::Xor => UpdateOp::Xor,
                UpdateOp::Rotl => UpdateOp::Rotr,
                UpdateOp::Rotr => UpdateOp::Rotl,
            },
            x: x.clone(),
            e: e.clone(),
        },
        StmtKind::If { c, t, f, d } => StmtKind::If {
            c: d.clone(),
            t: invert(t),
            f: invert(f),
            d: c.clone(),
        },
        StmtKind::Loop { a, b, r, c } => StmtKind::Loop {
            a: c.clone(),
            b: invert(b),
            r: invert(r),
            c: a.clone(),
        },
        StmtKind::Call(p) => StmtKind::Uncall(p.clone()),
        StmtKind::Uncall(p) => StmtKind::Call(p.clone()),
        k @ (StmtKind::Skip | StmtKind::Swap(..)) => k.clone(),
    })
}

/// The updates of a statement list, the bodies of `if`s and loops
/// included.
fn updates(body: &[Stmt]) -> usize {
    body.iter()
        .map(|s| match &s.kind {
            StmtKind::Update { .. } => 1,
            StmtKind::If { t, f, .. } => updates(t) + updates(f),
            StmtKind::Loop { b, r, .. } => updates(b) + updates(r),
            _ => 0,
        })
        .sum()
}
