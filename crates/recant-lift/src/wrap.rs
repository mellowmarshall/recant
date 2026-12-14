//! The program with the data memory (#360, inlined #679, store-through #685):
//! a function that touches arrays (`crate::memory`) is lifted as the scalar
//! program on its words ([`crate::Lifted::module`]: the words loaded are
//! inputs, the words stored results) wrapped inline in moves between the data
//! memory and the store.
//!
//! Two inline forms exist, both with no helper procedures but the
//! callees' (#1026, kept before `main`; #1031 lets a function with
//! arrays call them):
//!
//! - **Classic** (`Contract::Consume`, `#387` written arrays, `< 2` stored
//!   words, or a scalar body with run-time memory reads in `C`/`inv(C)`):
//!   `<load moves>; C'; <store moves>` where each stored word has its own
//!   output variable swapped into `m[a]` at the end.
//! - **Store-through** (#685: `Contract::Copy`, no `#387` written arrays,
//!   `>= 2` stored words, no memory statements in `C` or `inv(C)`, and every
//!   stored copy is an update or a power-of-2 masked load disjoint from stored
//!   addresses):
//!   `<load moves>; C; copy_rets; (s op= e_0; s <=> m[a_0]); ...; inv(C)`
//!   where all stored words stream through one scratch variable `s` directly
//!   into the cleared data words `m[a_j]` at the copy point, trimming the
//!   `stored_count - 1` redundant output variables from `program.vars` and
//!   avoiding live-variable spills across `inv(C)`.
//!
//! In both forms:
//! - `<load moves>` moves each touched word into its input variable: `x <=>
//!   m[a]` (EXCH) for a word the function stores, so `m[a]` is 0 for the
//!   move back, and `x ^= m[a]` (MXOR, the memory unchanged) for a word it
//!   only reads.
//! - Forward runs map the store (the integer inputs, every other variable 0)
//!   and a data memory holding the arrays (the layout of `crate::memory`,
//!   each element zero-extended) to the data memory with each stored word
//!   replaced by its result, the returned words in their output variables
//!   and, under the copy contract, each touched word in its input variable;
//!   under the consuming contract every variable but the returned words' is 0.
//!
//! **A stop in the body.** A run that stops inside `C'` (an unrolled loop's
//! bound passed, `SAssert`) stops with the stored words moved out of the
//! data memory (they read 0 there) and into the store: outside every claim,
//! as any stopped run's state is. Every address is a constant the lifter
//! proved inside its array (`crate::memory`), and below `msize`.

use crate::consume::Contract;
use crate::embed::Lifted;
use crate::memory::{Memory, Word};
use recant_ast::ast::{BinOp, Expr, ExprKind, MemOp, Name, Procedure, Program, Stmt, StmtKind};
use recant_ast::check::MAIN;
use recant_ast::span::Span;
use recant_mir::ir::Module;
use recant_mir::lower::lower;
use recant_mir::wf;

/// The fuel the wrapped program needs: the scalar program's (the moves
/// are inline straight-line memory statements).
pub const FUEL: u32 = crate::embed::FUEL;

/// A lifted function's program with the data memory.
#[derive(Clone, Debug)]
pub struct Wrapped {
    /// The arrays, their layout and the words touched.
    pub memory: Memory,
    /// The store variable of each touched word (its input variable), in
    /// [`Memory::words`] order.
    pub inputs: Vec<usize>,
    /// The store variable of each stored word (its result's output — or the
    /// single shared scratch variable under store-through), in
    /// [`Memory::words`] order of the stored ones.
    pub outputs: Vec<usize>,
    /// The program as a core syntax tree.
    pub program: Program,
    /// The program in R-MIR: the callees' procedures, then `main` with the
    /// load and store moves
    /// inlined around the scalar body (or streamed through one scratch
    /// variable at the copy point).
    pub module: Module,
}

impl Wrapped {
    /// The data memory's size.
    pub fn msize(&self) -> u32 {
        self.memory.msize()
    }

    /// The start store of the wrapped program: the integer inputs (each
    /// cut to its width), then zeros.
    pub fn store(&self, l: &Lifted, args: &[u32]) -> Vec<u32> {
        let mut s = l.store(args);
        s.truncate(args.len());
        s.resize(self.module.vars.len(), 0);
        s
    }

    /// The entry contract: per variable, the bits its start store
    /// ([`Wrapped::store`]) makes 0 for every integer argument (each
    /// argument's bits at and above its width, all of every other
    /// variable).
    pub fn contract(&self, l: &Lifted) -> Vec<u32> {
        let ones = vec![u32::MAX; l.inputs.len() - self.memory.words.len()];
        self.store(l, &ones).iter().map(|x| !x).collect()
    }

    /// The variable index in `self.module.vars` matching `scalar_var` in
    /// `l.module.vars`, or `None` if store-through dropped that output.
    pub fn var(&self, l: &Lifted, scalar_var: usize) -> Option<usize> {
        let name = l.module.vars.get(scalar_var)?;
        self.module.vars.iter().position(|v| v == name)
    }
}

fn name(t: &str) -> Name {
    Name {
        text: t.to_string(),
        span: Span::default(),
    }
}

fn stmt(kind: StmtKind) -> Stmt {
    Stmt {
        kind,
        span: Span::default(),
    }
}

fn mem(op: MemOp, x: &str, a: u32) -> Stmt {
    stmt(StmtKind::Mem {
        op,
        x: name(x),
        e: Expr {
            kind: ExprKind::Lit(a),
            span: Span::default(),
        },
    })
}

/// Does `stmts` contain any `Mem` (or conservatively `Call`/`Uncall`)
/// statement at any nesting depth?
fn has_mem(stmts: &[Stmt]) -> bool {
    stmts.iter().any(|s| match &s.kind {
        StmtKind::Mem { .. } | StmtKind::Call(_) | StmtKind::Uncall(_) => true,
        StmtKind::If { t, f, .. } => has_mem(t) || has_mem(f),
        StmtKind::Loop { b, r, .. } => has_mem(b) || has_mem(r),
        StmtKind::Skip
        | StmtKind::Update { .. }
        | StmtKind::Swap(_, _)
        | StmtKind::Park { .. }
        | StmtKind::Wake { .. }
        | StmtKind::Burn(_)
        | StmtKind::InExch(_)
        | StmtKind::InEnd(_)
        | StmtKind::OutCommit(_) => false,
    })
}

/// Closed address range `[lo, hi]` guaranteed for all 32-bit values of any
/// index variable in a `crate::store::bounded_address` expression, or `None`
/// when unmasked.
fn bounded_addr_range(e: &Expr) -> Option<(u32, u32)> {
    match &e.kind {
        ExprKind::Lit(a) => Some((*a, *a)),
        ExprKind::Bin(BinOp::And, _, r) => match r.kind {
            ExprKind::Lit(mask) => Some((0, mask)),
            _ => None,
        },
        ExprKind::Bin(BinOp::Add, l, r) => match (&l.kind, &r.kind) {
            (ExprKind::Lit(base), ExprKind::Bin(BinOp::And, _, m)) => match m.kind {
                ExprKind::Lit(mask) => base.checked_add(mask).map(|hi| (*base, hi)),
                _ => None,
            },
            _ => None,
        },
        ExprKind::Var(_)
        | ExprKind::Bin(_, _, _)
        | ExprKind::Not(_)
        | ExprKind::Shift(_, _, _)
        | ExprKind::Wide(..) => None,
    }
}

/// Does `e` mention variable `var`?
fn expr_mentions(e: &Expr, var: &str) -> bool {
    match &e.kind {
        ExprKind::Lit(_) => false,
        ExprKind::Var(n) => n.text == var,
        ExprKind::Bin(_, a, b) => expr_mentions(a, var) || expr_mentions(b, var),
        ExprKind::Not(a) | ExprKind::Shift(_, a, _) => expr_mentions(a, var),
        ExprKind::Wide(_, args) => args.iter().any(|a| expr_mentions(a, var)),
    }
}

/// Retarget a copy-out statement (`Update` or `MemOp::Xor`) to write `scratch`.
fn retarget_copy(s: &Stmt, scratch: &str) -> Option<Stmt> {
    let kind = match &s.kind {
        StmtKind::Update { op, x, e } if !expr_mentions(e, scratch) => StmtKind::Update {
            op: *op,
            x: Name {
                text: scratch.to_string(),
                span: x.span,
            },
            e: e.clone(),
        },
        StmtKind::Mem {
            op: MemOp::Xor,
            x,
            e,
        } if !expr_mentions(e, scratch) => StmtKind::Mem {
            op: MemOp::Xor,
            x: Name {
                text: scratch.to_string(),
                span: x.span,
            },
            e: e.clone(),
        },
        _ => return None,
    };
    Some(Stmt { kind, span: s.span })
}

/// Try to build the `#685` store-through body, variable list, and output map
/// when the scalar program meets every store-through precondition.
fn try_store_through(
    l: &Lifted,
    memory: &Memory,
    vars: &[&str],
    lifted_body: &[Stmt],
    load: &[Stmt],
    stored: &[&Word],
    rets: usize,
) -> Option<(Vec<Name>, Vec<Stmt>, Vec<usize>)> {
    let written = memory.arrays.iter().any(|a| a.shadow.is_some());
    // an erased program (#762) has no `inv(C)` tail to stream around
    if l.contract != Contract::Copy || l.erased || written || stored.len() < 2 {
        return None;
    }
    let n_out = l.outputs.len();
    if lifted_body.len() < n_out || !(lifted_body.len() - n_out).is_multiple_of(2) {
        return None;
    }
    let s_idx = l.outputs[rets];
    if !l.outputs[rets..]
        .iter()
        .copied()
        .eq(s_idx..s_idx + stored.len())
    {
        return None;
    }
    let c_len = (lifted_body.len() - n_out) / 2;
    let compute = &lifted_body[..c_len];
    let copy_rets = &lifted_body[c_len..c_len + rets];
    let copy_stored = &lifted_body[c_len + rets..c_len + n_out];
    let uncompute = &lifted_body[c_len + n_out..];
    if has_mem(compute) || has_mem(uncompute) {
        return None;
    }
    let stored_addrs: Vec<u32> = stored.iter().map(|w| memory.address(w)).collect();
    let s_name = vars[s_idx];
    let mut stream = Vec::with_capacity(2 * stored.len());
    for (j, (st, w)) in copy_stored.iter().zip(stored).enumerate() {
        let expected_var = vars[l.outputs[rets + j]];
        match &st.kind {
            StmtKind::Update { x, .. } if x.text == expected_var => {}
            StmtKind::Mem {
                op: MemOp::Xor,
                x,
                e,
            } if x.text == expected_var => {
                let (lo, hi) = bounded_addr_range(e)?;
                if stored_addrs.iter().any(|&a| a >= lo && a <= hi) {
                    return None;
                }
            }
            _ => return None,
        }
        stream.push(retarget_copy(st, s_name)?);
        stream.push(mem(MemOp::Exch, s_name, memory.address(w)));
    }
    let dropped_start = s_idx + 1;
    let dropped_end = s_idx + stored.len();
    let kept_vars: Vec<Name> = l
        .program
        .vars
        .iter()
        .enumerate()
        .filter(|&(i, _)| !(dropped_start..dropped_end).contains(&i))
        .map(|(_, v)| v.clone())
        .collect();
    let mut main = Vec::with_capacity(load.len() + lifted_body.len() + stored.len());
    main.extend_from_slice(load);
    main.extend_from_slice(compute);
    main.extend_from_slice(copy_rets);
    main.extend(stream);
    main.extend_from_slice(uncompute);
    Some((kept_vars, main, vec![s_idx; stored.len()]))
}

/// The wrapped program of `l`, whose function has the arrays `memory`.
pub fn wrap(l: &Lifted, memory: Memory) -> Result<Wrapped, String> {
    let vars: Vec<&str> = l.program.vars.iter().map(|v| v.text.as_str()).collect();
    let first = l.inputs.len() - memory.words.len();
    let inputs: Vec<usize> = (first..l.inputs.len()).collect();
    let stored: Vec<&Word> = memory.words.iter().filter(|w| w.stored).collect();
    let rets = l.outputs.len() - stored.len();
    let mut load = Vec::new();
    for (w, x) in memory.words.iter().zip(&inputs) {
        let op = if w.stored { MemOp::Exch } else { MemOp::Xor };
        load.push(mem(op, vars[*x], memory.address(w)));
    }
    let lifted = l
        .program
        .procs
        .iter()
        .find(|p| p.name.text == MAIN)
        .ok_or("the scalar program has no main")?;
    let (prog_vars, main, outputs) = if let Some(st) =
        try_store_through(l, &memory, &vars, &lifted.body, &load, &stored, rets)
    {
        st
    } else {
        let outputs = l.outputs[rets..].to_vec();
        let save: Vec<Stmt> = stored
            .iter()
            .zip(&outputs)
            .map(|(w, y)| mem(MemOp::Exch, vars[*y], memory.address(w)))
            .collect();
        let mut main = load;
        main.extend(lifted.body.iter().cloned());
        main.extend(save);
        (l.program.vars.clone(), main, outputs)
    };
    // the callees' procedures (#1026) first, as the scalar program has
    // them: they touch no array (`crate::scall_module`)
    let mut procs: Vec<Procedure> = l
        .program
        .procs
        .iter()
        .filter(|p| p.name.text != MAIN)
        .cloned()
        .collect();
    procs.push(Procedure {
        body: main,
        ..lifted.clone()
    });
    let program = Program {
        vars: prog_vars,
        procs,
        span: Span::default(),
    };
    let module = lower(&program).map_err(|d| format!("{d:?}"))?;
    wf::check(&module).map_err(|e| format!("{e:?}"))?;
    Ok(Wrapped {
        memory,
        inputs,
        outputs,
        program,
        module,
    })
}
