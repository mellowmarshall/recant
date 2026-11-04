//! The reversible embedding: the store is the inputs, the output and the
//! ancillas, all zero but the inputs. The program is the compute half `C`
//! (`crate::walk`), the copy `out ^= r` of the returned value, and the
//! uncompute half `inv(C)`: the statements of `C` inverted (core.bend's
//! `inv`) in reverse order. After `inv(C)` every ancilla is zero again, so
//! the run maps `(x, 0, 0)` to `(x, f(x), 0)` and leaves no garbage; run
//! backward it maps `(x, f(x), 0)` back to `(x, 0, 0)`.

use crate::cfg::Cfg;
use crate::error::Error;
use crate::parse;
use crate::relation::Header;
use crate::walk::{Role, Walk, ident, stmt, update};
use recant_mir::ir::Module;
use recant_mir::lower::lower;
use recant_mir::wf::{self, Checked, WfError};
use recant_syntax::ast::{Name, Procedure, Program, Stmt, StmtKind, UpdateOp};
use recant_syntax::check::MAIN;
use recant_syntax::span::Span;

/// The fuel a lifted program needs: one unit for `main` and one for the
/// loops it holds (they do not nest).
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

/// Lift function `@name` of the LLVM IR text `ir`.
pub fn lift(ir: &str, name: &str) -> Result<Lifted, Error> {
    let f = parse::function(ir, name)?;
    let cfg = Cfg::new(&f)?;
    let inputs: Vec<String> = f
        .params
        .iter()
        .enumerate()
        .map(|(i, (p, _))| format!("in{i}_{}", ident(p)))
        .collect();
    let mut w = Walk::new(&f, cfg, &inputs);
    let compute = w.region(0, None)?;
    let ret = w
        .ret
        .take()
        .ok_or_else(|| Error::Internal("no return".to_string()))?;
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
    let module = lower(&program).map_err(|d| Error::Internal(format!("{d:?}")))?;
    if let Err(e) = wf::check(&module) {
        return Err(Error::Internal(format!("{e:?}")));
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
