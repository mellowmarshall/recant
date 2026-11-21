//! The program with the data memory (#360, inlined #679): a function that
//! touches arrays (`crate::memory`) is lifted as the scalar program on its
//! words ([`crate::Lifted::module`]: the words loaded are inputs, the words
//! stored results) wrapped inline in moves between the data memory and the
//! store. Its `main` is
//!
//! ```text
//! <load moves>; C'; <store moves>
//! ```
//!
//! with no helper procedures or calls:
//!
//! - `<load moves>` moves each touched word into its input variable: `x <=>
//!   m[a]` (EXCH) for a word the function stores, so `m[a]` is 0 for the
//!   move back, and `x ^= m[a]` (MXOR, the memory unchanged) for a word it
//!   only reads.
//! - `C'` is the scalar program, the same statements as
//!   [`crate::Lifted::program`]'s `main`: it reads and writes its touched
//!   array words through variables (and may still contain shadow-fill and
//!   shadow-copy moves for `#387` written arrays).
//! - `<store moves>` moves each stored result word into its data word, `y
//!   <=> m[a]` (EXCH into the 0 that the load move left), so the variable
//!   is 0 again.
//!
//! So a forward run maps the store (the integer inputs, every other
//! variable 0) and a data memory holding the arrays (the layout of
//! `crate::memory`, each element zero-extended) to the data memory with
//! each stored word replaced by its result, the returned words in their
//! output variables and, under the copy contract, each touched word in
//! its input variable (the inputs unchanged, moved out of the memory);
//! under the consuming contract every variable but the returned words'
//! is 0.
//!
//! **A stop in the body.** A run that stops inside `C'` (an unrolled
//! loop's bound passed, `SAssert`) stops with the stored words moved out
//! of the data memory (they read 0 there) and into the store: outside
//! every claim, as any stopped run's state is. Every address is a constant the lifter proved inside its array
//! (`crate::memory`), and below `msize`.

use crate::embed::Lifted;
use crate::memory::Memory;
use recant_mir::ir::Module;
use recant_mir::lower::lower;
use recant_mir::wf;
use recant_syntax::ast::{Expr, ExprKind, MemOp, Name, Procedure, Program, Stmt, StmtKind};
use recant_syntax::check::MAIN;
use recant_syntax::span::Span;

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
    /// The store variable of each stored word (its result's output), in
    /// [`Memory::words`] order of the stored ones.
    pub outputs: Vec<usize>,
    /// The program as a core syntax tree.
    pub program: Program,
    /// The program in R-MIR: `main` alone, with the load and store moves
    /// inlined around the scalar body.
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

/// The wrapped program of `l`, whose function has the arrays `memory`.
pub fn wrap(l: &Lifted, memory: Memory) -> Result<Wrapped, String> {
    let vars: Vec<&str> = l.program.vars.iter().map(|v| v.text.as_str()).collect();
    let first = l.inputs.len() - memory.words.len();
    let inputs: Vec<usize> = (first..l.inputs.len()).collect();
    let rets = l.outputs.len() - memory.words.iter().filter(|w| w.stored).count();
    let outputs = l.outputs[rets..].to_vec();
    let mut load = Vec::new();
    for (w, x) in memory.words.iter().zip(&inputs) {
        let op = if w.stored { MemOp::Exch } else { MemOp::Xor };
        load.push(mem(op, vars[*x], memory.address(w)));
    }
    let save: Vec<Stmt> = memory
        .words
        .iter()
        .filter(|w| w.stored)
        .zip(&outputs)
        .map(|(w, y)| mem(MemOp::Exch, vars[*y], memory.address(w)))
        .collect();
    let lifted = l
        .program
        .procs
        .iter()
        .find(|p| p.name.text == MAIN)
        .ok_or("the scalar program has no main")?;
    let mut main = load;
    main.extend(lifted.body.iter().cloned());
    main.extend(save);
    let program = Program {
        vars: l.program.vars.clone(),
        procs: vec![Procedure {
            body: main,
            ..lifted.clone()
        }],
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
